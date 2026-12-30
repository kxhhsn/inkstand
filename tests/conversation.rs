//! Whole conversations: recording, recognition, decisions, tools, speech and
//! memory. The model is a stand-in that says what the test wants, so this
//! checks what the program makes of a decision, and not how good one is.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Bench, REMOTE, last_reply, speech};
use inkstand::remote::Signal;
use inkstand::remote::atvv::Event;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn with(mut config: Value, extra: Value) -> Value {
    config.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    config
}

fn local(extra: Value) -> Value {
    with(json!({"ai_provider": "local", "captions": "off", "memory_enabled": true}), extra)
}

fn online(extra: Value) -> Value {
    let config = json!({"ai_provider": "online", "online_model": "gpt-b", "asr_provider": "online", "tts_provider": "online",
        "captions": "off", "memory_enabled": true, "online_api_key": "sk-chat-1234567890", "online_asr_api_key": "sk-asr-1234567890",
        "online_tts_api_key": "sk-tts-1234567890"});
    with(config, extra)
}

/// One of the user's own addresses, and the name a model has for it.
fn address(b: &Bench, item: Value) -> String {
    let path = item["url"].as_str().unwrap().to_string();
    let item = with(item, json!({"url": format!("{}{path}", b.url)}));
    b.core.queries.save(&item).unwrap().alias()
}

async fn state(b: &Bench, name: &str) -> Value {
    b.api("GET", "/api/state", Value::Null).await.1[name].clone()
}

async fn loudness(b: &Bench) -> Value {
    b.api("POST", "/api/music/volume", json!({})).await.1["percent"].clone()
}

async fn until_it_speaks(b: &Bench) {
    let end = Instant::now() + Duration::from_secs(5);
    while b.core.conversation().is_none_or(|o| o.title != "正在回答") {
        assert!(Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ---------------------------------------------------------------- talk

#[tokio::test]
async fn a_question_is_heard_answered_spoken_and_remembered() {
    let b = Bench::new(local(json!({"cities": ["上海", "北京"]}))).await;
    b.core.edit_memory("add_fact", "我喜欢喝茶", "").await.unwrap();
    b.mock.talk("你可以喝**龙井**。它清香爽口，很适合下午。");
    let seen = b.say("下午喝点什么好").await;
    let titles: Vec<&str> = seen.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(titles.first(), Some(&"正在听"));
    assert!(titles.contains(&"正在思考") && titles.last() == Some(&"正在回答"), "{titles:?}");
    assert_eq!(last_reply(&seen), "你可以喝龙井。它清香爽口，很适合下午。");
    assert_eq!(b.mock.spoken(), ["你可以喝龙井。它清香爽口，很适合下午。"], "only once");

    // The model has to know what there is and what it is, and decides twice
    // because it began to talk without having done anything.
    let chats = b.mock.chats();
    assert_eq!(chats.len(), 2);
    let system = chats[0][0]["content"].as_str().unwrap();
    for part in [
        "我的中文语音助手",
        "你通过工具控制",
        "当前对话模型：talker",
        "屏幕上的城市：上海、北京",
        "收藏的电台：中国之声",
        " 我喜欢喝茶。",
    ] {
        assert!(system.contains(part), "{part}: {system}");
    }
    let question = chats[0].last().unwrap()["content"].as_str().unwrap();
    assert!(question.starts_with("（现在是 20") && question.ends_with("）\n下午喝点什么好"), "{question}");
    assert!(question.contains("。音乐：没有播放。") && question.contains("屏幕显示：首页。"), "{question}");
    assert_eq!(chats[1][..chats[1].len() - 1], chats[0][..chats[0].len() - 1]);
    let again = chats[1].last().unwrap()["content"].as_str().unwrap();
    assert!(again.starts_with(question) && again.contains("这一轮还没有调用过任何工具"), "{again}");
    let memory = b.core.memory.all().unwrap();
    assert_eq!((memory.turns.len(), memory.turns[0].reply.as_str()), (1, "你可以喝龙井。它清香爽口，很适合下午。"));

    // The next question brings the earlier turn along, as it was.
    b.mock.talk("不客气，祝你下午愉快。");
    b.say("谢谢你的建议").await;
    let messages = &b.mock.chats()[2];
    let roles: Vec<&str> = messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
    assert_eq!(messages[1], chats[1][1]);
    assert_eq!(messages[2]["content"], "你可以喝龙井。它清香爽口，很适合下午。");
}

/// Whether a server that has read one request can go on from there with the
/// next one. Two remarks to the model are one message.
fn grows(before: &Value, after: &Value) -> bool {
    let list = |request: &Value| request["messages"].as_array().unwrap().clone();
    let (before, after, same) = (list(before), list(after), before["tools"] == after["tools"]);
    let Some((last, others)) = before.split_last() else { return true };
    let text = |m: &Value| m["content"].as_str().unwrap_or("").to_string();
    let longer = |m: &Value| last["role"] == "user" && m["role"] == "user" && text(m).starts_with(&text(last));
    same && after.starts_with(others) && after.get(others.len()).is_some_and(|m| m == last || longer(m))
}

/// A server that reads slowly must never have to begin again.
#[tokio::test]
async fn a_conversation_only_grows() {
    for config in [local(json!({})), online(json!({})), online(json!({"call_format": "json"}))] {
        let json = config["call_format"] == "json";
        let b = Bench::new(config).await;
        b.core.edit_memory("add_fact", "我喜欢喝茶", "").await.unwrap();
        b.mock.quotes(json!([price("au", "黄金", 781.15, 0.38)]));
        let volume = |percent: i64| json!({"change": "set", "percent": percent});
        let act = |name: &str, arguments: Value| match json {
            true => b.mock.reply(&json!({"calls": [{"tool": name, "args": arguments}]}).to_string()),
            false => b.mock.reply_with(json!({"content": "", "reasoning_content": "想一想",
                "tool_calls": [{"function": {"name": name, "arguments": arguments}}]})),
        };
        let end = || if json { b.mock.reply(r#"{"finish":true}"#) } else { b.mock.step(&[], true) };
        let talk = |text: &str| b.mock.talk(&if json { json!({"say": text}).to_string() } else { text.into() });
        // An operation, a chat, a lookup, both in one question, one that was
        // ended without the answer, a failure, and a chat again.
        act("volume", volume(30));
        end();
        assert_eq!(last_reply(&b.say("小声点").await), "音量 30%。");
        talk("好的，晚安。");
        b.say("晚安").await;
        act("quote", json!({"names": ["黄金"]}));
        b.mock.reply(if json { r#"{"say":"黄金今天涨了。"}"# } else { "黄金今天涨了。" });
        b.say("黄金怎么样").await;
        act("quote", json!({"names": ["黄金"]}));
        act("show_page", json!({"page": "quotes"}));
        end();
        b.mock.reply(if json { r#"{"say":"还是涨的。"}"# } else { "还是涨的。" });
        assert_eq!(last_reply(&b.say("再看看，然后显示出来").await), "好的，已打开行情。还是涨的。");
        act("volume", json!({"change": "set"}));
        b.mock.reply(if json { r#"{"say":"要调到多少？"}"# } else { "要调到多少？" });
        b.say("调一下音量").await;
        talk("不客气。");
        b.say("谢谢").await;
        assert_eq!(b.mock.unused_replies(), 0);

        let mut all = [b.mock.asked("/api/chat"), b.mock.asked("/v1/chat/completions"), b.mock.ahead()].concat();
        all.sort_by_key(|asked| asked.at);
        assert_eq!((all.len(), b.mock.ahead().len()), (20, 6));
        for (i, pair) in all.windows(2).enumerate() {
            let (before, after) = (pair[0].json(), pair[1].json());
            assert!(grows(&before, &after), "{json} {i}\n{before:#}\n{after:#}");
        }
    }
}

/// What was said before is read while the user is still speaking.
#[tokio::test]
async fn a_server_of_the_user_reads_ahead() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.act("volume", json!({"change": "set", "percent": 30}));
    b.say("小声点").await;
    let [first] = &b.mock.ahead()[..] else { panic!() };
    // Nothing was said before, so these are only the rules and the tools.
    let (body, asked) = (first.json(), b.mock.asked("/v1/chat/completions"));
    assert_eq!((&body["max_tokens"], &body["stream"]), (&json!(1), &json!(false)));
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    // Nobody really speaks here, so both go out at nearly the same time.
    let words = b.mock.asked("/v1/audio/transcriptions")[0].at + Duration::from_millis(500);
    assert!(first.at < words && first.at < asked[0].at && grows(&body, &asked[0].json()));

    // The question waits until that is done. Whoever presses the key again
    // meanwhile does not start it anew.
    b.mock.forget();
    b.mock.slow(Duration::from_millis(400));
    b.mock.talk("好的。");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    b.core.on_signal(REMOTE, Signal::Voice(Event::Aborted));
    b.say("谢谢").await;
    let (ahead, asked) = (b.mock.ahead(), b.mock.asked("/v1/chat/completions"));
    assert_eq!((ahead.len(), asked.len()), (1, 2));
    assert!(asked[0].at - ahead[0].at >= Duration::from_millis(400) && grows(&ahead[0].json(), &asked[0].json()));
    assert_eq!(ahead[0].json()["messages"].as_array().unwrap().last().unwrap()["role"], "tool", "the end of before");

    // A server that wants the user to have the last word gets it like that.
    b.mock.forget();
    b.mock.slow(Duration::ZERO);
    b.mock.be_strict();
    b.mock.talk("明天见。");
    b.say("再见").await;
    let last = |i: usize| b.mock.ahead()[i].json()["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((b.mock.ahead().len(), &last(0)["role"], &last(1)["role"]), (2, &json!("assistant"), &json!("user")));

    // Whoever types is done already.
    b.mock.forget();
    b.mock.talk("在的。");
    b.core.ask("在吗").unwrap();
    b.watch().await;
    assert!(b.mock.ahead().is_empty() && b.mock.chats().len() == 2);
}

#[tokio::test]
async fn speaking_starts_before_the_answer_is_complete() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.slow(Duration::from_millis(40));
    b.mock.reply("好的。");
    b.mock
        .reply("第一句话已经写好了。后面还有很多很多内容，需要慢慢地写出来，所以第一句应该先说。最后是结尾的一句话。");
    b.say("讲讲这个").await;
    let spoken = b.mock.asked("/v1/audio/speech");
    assert_eq!(spoken.len(), 3, "{:?}", b.mock.spoken());
    let started = b.mock.asked("/api/chat")[1].at;
    let (first, last) = (spoken[0].at - started, spoken[2].at - started);
    assert!(first < Duration::from_millis(700) && last > Duration::from_millis(700), "{first:?} {last:?}");
}

/// No words are special to the program, however short they are.
#[tokio::test]
async fn every_sentence_is_up_to_the_model() {
    let b = Bench::new(local(json!({}))).await;
    for words in ["下一首", "打开天气页面", "暂停音乐", "记住我喜欢爬山", "现在几点了", "音量调到30"]
    {
        let before = b.mock.chats().len();
        b.mock.talk("我在听，您继续说。");
        assert_eq!(last_reply(&b.say(words).await), "我在听，您继续说。", "{words}");
        assert_eq!(b.mock.chats().len(), before + 2, "{words}");
        let question = b.mock.chats()[before].last().unwrap()["content"].as_str().unwrap().to_string();
        assert!(question.ends_with(&format!("\n{words}")), "{question}");
    }
    assert!(b.core.memory.all().unwrap().facts.is_empty());
    assert_eq!(state(&b, "page").await, "home");
}

#[tokio::test]
async fn a_model_without_words_is_asked_again() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.reply("");
    b.mock.talk("这个我做不到，因为没有合适的工具。");
    assert_eq!(last_reply(&b.say("帮我订一张电影票").await), "这个我做不到，因为没有合适的工具。");
    for _ in 0..3 {
        b.mock.reply(" …\n");
    }
    assert_eq!(last_reply(&b.say("没有成功").await), "对话模型没有给出可以使用的回答，请换个说法再试一次。");
    // That is no example to learn from, so it is not told as words of the model.
    let turns = b.core.memory.all().unwrap().turns;
    assert_eq!(turns.iter().map(|t| t.done).collect::<Vec<_>>(), [false, true]);
    b.mock.talk("好的。");
    b.say("那算了吧").await;
    let messages = b.mock.chats().pop().unwrap();
    let told: String = messages.iter().map(|m| m["content"].as_str().unwrap()).collect();
    assert!(told.contains("（程序：这句话没有得到回答。）") && !told.contains("请换个说法再试"), "{told}");
}

#[tokio::test]
async fn an_answer_can_be_stopped_and_repeated() {
    let b = Bench::new(local(json!({}))).await;
    b.core.action("", "repeat_answer", false).await.unwrap();
    assert!(b.core.conversation().is_none(), "there is nothing yet");
    b.mock.talk("今天是个好日子，适合出门走走。");
    b.say("说点什么").await;
    b.core.action("", "repeat_answer", false).await.unwrap();
    let seen = b.watch().await;
    assert_eq!((seen.last().unwrap().1.as_str(), last_reply(&seen)), ("说点什么", "今天是个好日子，适合出门走走。"));
    assert_eq!(b.mock.chats().len(), 2);
    assert_eq!(b.core.memory.all().unwrap().turns.len(), 1, "a repetition is no new turn");
    b.mock.speech(3000);
    b.core.action("", "repeat_answer", false).await.unwrap();
    until_it_speaks(&b).await;
    b.core.action("", "stop_talking", false).await.unwrap();
    assert!(b.core.conversation().is_none());
}

#[tokio::test]
async fn silence_is_not_sent_to_anybody() {
    let b = Bench::new(local(json!({}))).await;
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    b.core.on_signal(REMOTE, Signal::Voice(Event::Complete(vec![0; 64_000])));
    assert_eq!(last_reply(&b.watch().await), "没有听到声音。请按住按键，在提示出现后说话，说完再松开。");
    assert!(b.mock.asked("/v1/audio/transcriptions").is_empty());
}

#[tokio::test]
async fn nobody_talks_for_nothing_while_a_model_is_missing() {
    let b = Bench::new(local(json!({"local_asr_model": ""}))).await;
    let missing = |what: &str| format!("还没有选择{what}模型，请在控制页面的“AI 模型”中选择。");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    let shown = b.core.conversation().unwrap();
    assert_eq!((shown.title, shown.reply), ("暂时无法处理", missing("语音识别")), "while the key is still down");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Complete(speech())));
    assert_eq!(last_reply(&b.watch().await), missing("语音识别"));
    // Typed words need no recognition, but somebody has to answer them.
    b.core.set_config(&json!({"text_model": "", "local_asr_model": "listener"})).unwrap();
    b.core.ask("几点了").unwrap();
    assert_eq!(last_reply(&b.watch().await), missing("对话"));
    assert!(
        b.mock.asked("/v1/audio/transcriptions").is_empty() && b.mock.chats().is_empty() && b.mock.ahead().is_empty()
    );
}

#[tokio::test]
async fn an_answer_without_a_voice_is_there_to_be_read() {
    let b = Bench::new(local(json!({"local_tts_model": ""}))).await;
    b.mock.talk("现在是下午三点。外面不冷。");
    let started = Instant::now();
    let seen = b.say("几点了，冷不冷").await;
    // This is no failure, and lasts as long as one needs to read it.
    assert_eq!((seen.last().unwrap().0.as_str(), last_reply(&seen)), ("正在回答", "现在是下午三点。外面不冷。"));
    assert!(started.elapsed() > Duration::from_millis(3500), "{:?}", started.elapsed());
    assert!(b.mock.spoken().is_empty());
}

/// A server gives up what nobody uses, and needs a while to load it again.
#[tokio::test]
async fn the_models_of_the_user_are_loaded_a_step_ahead() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.talk("我在听。");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let loaded =
        |b: &Bench| b.mock.asked("/api/generate").iter().map(|a| a.json()["model"].clone()).collect::<Vec<_>>();
    assert_eq!(loaded(&b), ["listener"]);
    b.mock.hear("在吗");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Complete(speech())));
    b.watch().await;
    assert_eq!(loaded(&b), ["listener", "speaker"]);
    assert!(b.mock.asked("/api/generate")[1].at < b.mock.asked("/v1/audio/speech")[0].at);
    // The model of the conversation is loaded already, and otherwise than this
    // would do it.
    let b = Bench::new(local(json!({"local_asr_model": "talker", "local_tts_model": "talker"}))).await;
    b.mock.talk("我在听。");
    b.say("在吗").await;
    assert!(loaded(&b).is_empty());
    // Online services have everything ready.
    let b = Bench::new(online(json!({}))).await;
    b.mock.talk("我在听。");
    b.say("在吗").await;
    assert!(loaded(&b).is_empty());
}

#[tokio::test]
async fn questions_can_be_typed() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.talk("打字也可以的。");
    let (status, _) = b.api("POST", "/api/talk", json!({"text": " 可以打字问吗 "})).await;
    assert_eq!(status, 200);
    let seen = b.watch().await;
    assert_eq!((seen.last().unwrap().1.as_str(), last_reply(&seen)), ("可以打字问吗", "打字也可以的。"));
    assert!(b.mock.asked("/v1/audio/transcriptions").is_empty());
    assert_eq!(b.api("POST", "/api/talk", json!({"text": " "})).await.0, 400);
}

#[tokio::test]
async fn failures_are_shown_and_do_not_block_the_next_question() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.break_path("/v1/audio/transcriptions");
    let seen = b.say("听得到吗").await;
    assert_eq!(
        (seen.last().unwrap().0.as_str(), last_reply(&seen)),
        ("暂时无法处理", "本机的语音识别没有回应。请在“AI 模型”页检查语音识别服务。")
    );
    b.mock.repair();
    // Without speech the answer can still be read, and it is remembered.
    b.mock.break_path("/v1/audio/speech");
    b.mock.talk("听得到。");
    let started = Instant::now();
    let seen = b.say("听得到吗").await;
    assert_eq!((seen.last().unwrap().0.as_str(), last_reply(&seen)), ("无法播报，请看文字", "听得到。"));
    assert!(started.elapsed() > Duration::from_secs(2));
    assert_eq!(b.core.memory.all().unwrap().turns.len(), 1);
}

#[tokio::test]
async fn a_new_question_interrupts_the_answer() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.speech(3000);
    b.mock.talk("这是一个很长的回答，需要说很久很久才能全部说完，而且后面还有更多的话。");
    b.mock.hear("讲个故事");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    b.core.on_signal(REMOTE, Signal::Voice(Event::Complete(speech())));
    until_it_speaks(&b).await;
    b.mock.speech(1);
    b.mock.talk("好的，换一个话题。");
    assert_eq!(last_reply(&b.say("换个话题").await), "好的，换一个话题。");
    // Whoever interrupts an answer often corrects it, so it is remembered too.
    let turns = b.core.memory.all().unwrap().turns;
    let said: Vec<(&str, &str, bool)> =
        turns.iter().map(|t| (t.transcript.as_str(), t.reply.as_str(), t.done)).collect();
    let cut = "这是一个很长的回答，需要说很久很久才能全部说完…";
    assert_eq!(said, [("讲个故事", cut, false), ("换个话题", "好的，换一个话题。", false)]);
    assert!(b.mock.chats().last().unwrap().iter().any(|m| m["role"] == "assistant" && m["content"] == cut));
    // Releasing the key without a word ends the conversation.
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    assert_eq!(b.core.conversation().unwrap().title, "正在听");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Aborted));
    assert!(b.core.conversation().is_none());
}

#[tokio::test]
async fn captions_follow_the_speech() {
    let b = Bench::new(local(json!({"captions": "on"}))).await;
    b.mock.hear("今天");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Started));
    b.core.on_signal(REMOTE, Signal::Voice(Event::Partial(speech())));
    let end = Instant::now() + Duration::from_secs(5);
    while b.core.conversation().is_none_or(|o| o.user != "今天") {
        assert!(Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    b.mock.talk("今天是个好天气，适合出门走走。");
    b.mock.hear("今天适合出门吗");
    b.core.on_signal(REMOTE, Signal::Voice(Event::Complete(speech())));
    assert_eq!(b.watch().await.last().unwrap().1, "今天适合出门吗");
}

#[tokio::test]
async fn a_touch_ends_an_answer() {
    let b = Bench::new(local(json!({}))).await;
    for touch in [true, false] {
        b.mock.talk("这是一个很长很长的回答，要说上好一会儿。");
        b.mock.speech(3000);
        b.core.ask("随便说说").unwrap();
        until_it_speaks(&b).await;
        b.core.action("", "down", false).await.unwrap();
        assert!(b.core.conversation().is_some(), "moving around does not end it");
        if touch {
            b.core.on_touch("", (500, 300), None).await.unwrap();
        } else {
            b.core.action("", "back", false).await.unwrap();
        }
        assert!(b.core.conversation().is_none());
    }
}

// ----------------------------------------------------------- decisions

fn price(symbol: &str, name: &str, price: f64, change: f64) -> Value {
    json!({"symbol": symbol, "name": name, "price": price, "change_percent": change, "currency": "元"})
}

#[tokio::test]
async fn a_model_decides_step_by_step_with_real_results() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.quotes(json!([price("au", "黄金", 781.15, 0.38), price("btc", "比特币", 87648.06, 1.26)]));
    b.mock.call("quote", json!({"names": ["黄金", "比特币", "不存在的"]}));
    b.mock.call("show_page", json!({"page": "quotes", "item": "比特币"}));
    b.mock.reply("比特币涨得多，涨了百分之一点二六。");
    let seen = b.say("黄金和比特币哪个涨得多，把涨得多的显示出来").await;
    // What was done is told at once, what was found out by the model.
    assert_eq!(last_reply(&seen), "好的，已打开比特币的行情。比特币涨得多，涨了百分之一点二六。");
    assert_eq!(state(&b, "page").await, "assets");
    let chats = b.mock.chats();
    assert_eq!(chats.len(), 3, "nobody is asked twice once something was done");
    let messages = &chats[2];
    let results: Vec<&Value> = messages.iter().filter(|m| m["role"] == "tool").collect();
    assert_eq!(results.len(), 2);
    let quotes: Value = serde_json::from_str(results[0]["content"].as_str().unwrap()).unwrap();
    assert_eq!(quotes["quotes"][1]["change_today"], "上涨 1.26%");
    assert_eq!((&quotes["ok"], &quotes["not_found"]), (&json!(true), &json!(["不存在的"])));
    assert_eq!(b.mock.results(), [json!({"ok": true, "report": "好的，已打开比特币的行情。"})]);

    // What was done stays known, together with its results.
    b.mock.talk("黄金涨了百分之零点三八。");
    b.say("那黄金呢").await;
    let messages = b.mock.chats().pop().unwrap();
    assert_eq!(messages.iter().filter(|m| m["role"] == "tool").count(), 2);
    assert!(messages.iter().any(|m| m["role"] == "tool" && m["content"].as_str().unwrap().contains("781.15")));
    let turns = b.core.memory.all().unwrap().turns;
    assert_eq!(turns.iter().map(|t| t.done).collect::<Vec<_>>(), [true, false]);
}

#[tokio::test]
async fn the_program_tells_at_once_what_was_done() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.step(&[("volume", json!({"change": "set", "percent": 30})), ("show_page", json!({"page": "clock"}))], true);
    assert_eq!(last_reply(&b.say("音量三十，然后显示时钟").await), "音量 30%。好的，已打开时钟。");
    assert_eq!(state(&b, "page").await, "clock");
    // The model only has to see whether anything is left. For that it gets the
    // words once more.
    let chats = b.mock.chats();
    let asked = chats[1].last().unwrap()["content"].as_str().unwrap();
    assert!(chats.len() == 2 && asked.contains("用户的原话是“音量三十，然后显示时钟”"), "{asked}");
    assert!(asked.contains("用户都听到了"), "{asked}");
    // A question beside the operation is answered, also in one breath with the end.
    let end = json!([{"function": {"name": "finish", "arguments": {}}}]);
    b.mock.call("volume", json!({"change": "set", "percent": 20}));
    b.mock.reply_with(json!({"content": "三乘以七等于二十一。", "tool_calls": end}));
    assert_eq!(last_reply(&b.say("小声点，三乘以七是多少").await), "音量 20%。三乘以七等于二十一。");
    // Only the last volume of a step is worth telling.
    let volume = |percent: i64| ("volume", json!({"change": "set", "percent": percent}));
    b.mock.step(&[volume(50), volume(40)], true);
    assert_eq!(last_reply(&b.say("先五十，再四十").await), "音量 40%。");
    // Whatever was looked up needs the words of the model.
    b.mock.step(&[("date", json!({"festival": "春节"})), ("show_page", json!({"page": "calendar"}))], true);
    b.mock.reply("离春节还有一段时间。");
    assert_eq!(last_reply(&b.say("离过年还有几天，再打开日历").await), "好的，已打开日历。离春节还有一段时间。");
    // Only the operation was read out, and the model is told so.
    let chats = b.mock.chats();
    let asked = chats[chats.len() - 2].last().unwrap()["content"].as_str().unwrap();
    assert!(asked.contains("查到的数据，用户还没有听到"), "{asked}");
    let asked = chats[chats.len() - 1].last().unwrap()["content"].as_str().unwrap();
    assert!(asked.contains("操作已经办完，请直接把用户关心的结果说出来"), "{asked}");
    // Nothing was done although it says so.
    b.mock.step(&[], true);
    b.mock.reply("这里没有可以控制的灯。");
    assert_eq!(last_reply(&b.say("把灯关了").await), "这里没有可以控制的灯。");
    let asked = b.mock.chats().pop().unwrap().pop().unwrap()["content"].as_str().unwrap().to_string();
    assert!(asked.contains("这一轮还没有调用过任何工具"), "{asked}");
}

#[tokio::test]
async fn failures_go_back_to_the_model() {
    let b = Bench::new(local(json!({"cities": ["上海", "北京"]}))).await;
    b.mock.step(
        &[
            ("show_page", json!({"page": "weather", "item": "火星"})),
            ("volume", json!({"change": "set", "percent": 20})),
            ("data_sources", json!({"kind": "weather"})),
            ("volume", json!({"change": "louder"})),
            ("no_such_tool", json!({})),
        ],
        false,
    );
    b.mock.call("show_page", json!({"page": "weather", "item": "北京"}));
    b.mock.reply("屏幕上没有火星，先给您看北京。");
    let answer = last_reply(&b.say("屏幕上看看火星的天气，声音小点").await).to_string();
    assert_eq!(answer, "好的，已打开北京的天气。屏幕上没有火星，先给您看北京。");
    let chats = b.mock.chats();
    let results: Vec<Value> = chats[1]
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!((&results[0]["ok"], &results[0]["executed"]), (&json!(false), &json!("no")));
    assert!(results[0]["error"].as_str().unwrap().contains("现有：上海、北京"), "{}", results[0]);
    assert_eq!(results[1]["error"], "前面的操作没有成功，这个没有执行");
    assert_eq!(
        (&results[2]["ok"], &results[2]["used_now"]),
        (&json!(true), &json!("Open-Meteo")),
        "looking does no harm"
    );
    assert_eq!(results[3]["error"], "前面的操作没有成功，这个没有执行");
    assert_eq!(results[4]["error"], "没有这个工具");
    assert_eq!(loudness(&b).await, 50, "the volume was not touched");
}

#[tokio::test]
async fn nothing_is_done_twice_by_mistake() {
    let b = Bench::new(local(json!({}))).await;
    let light = address(
        &b,
        json!({"name": "书房灯", "url": "/switch", "method": "POST", "body": "{\"to\":\"{{to}}\"}", "permission": "run"}),
    );
    let sent = || b.mock.asked("/switch").len();
    // The same twice in one step is a slip.
    b.mock.step(&[(&light, json!({"to": "off"})), (&light, json!({"to": "off"}))], false);
    b.mock.reply("灯关了。");
    b.say("把书房灯关了").await;
    assert_eq!(sent(), 1);
    assert_eq!(b.mock.results()[1]["error"], "同一步里已经有完全相同的操作，这个没有再执行");
    // Later it may be meant, but not without end.
    for _ in 0..7 {
        b.mock.call(&light, json!({"to": "off"}));
    }
    b.mock.reply("已经关了五次。");
    b.say("一直按那个开关").await;
    assert_eq!(sent(), 1 + 5);
    let last = b.mock.chats().pop().unwrap().pop().unwrap()["content"].as_str().unwrap().to_string();
    assert!(last.contains("不能再调用工具了"), "a model that goes in circles has to talk: {last}");

    // Nobody knows whether a request without an answer had an effect. It is
    // not sent again in this turn.
    b.mock.break_path("/switch");
    b.mock.call(&light, json!({"to": "on"}));
    b.mock.call(&light, json!({"to": "on"}));
    b.mock.reply("不确定灯有没有打开，请您看一下。");
    b.say("把书房灯打开").await;
    assert_eq!(sent(), 1 + 5 + 1);
    let result = &b.mock.results()[0];
    assert_eq!(result["executed"], "unknown");
    assert!(result["error"].as_str().unwrap().contains("没有再次执行"), "{result}");
}

#[tokio::test]
async fn a_failed_lookup_is_tried_once_more() {
    let b = Bench::new(local(json!({}))).await;
    let room = address(&b, json!({"name": "书房温度", "url": "/echo", "path": "list.0.value"}));
    b.mock.break_path("/echo");
    b.mock.call(&room, json!({}));
    b.mock.reply("现在查不到书房的温度。");
    b.say("书房多少度").await;
    assert_eq!(b.mock.asked("/echo").len(), 2);
    let result = &b.mock.results()[0];
    assert!(result["ok"] == false && result["executed"].is_null(), "{result}");
    b.mock.repair();
    b.mock.call(&room, json!({}));
    b.mock.reply("书房现在二十一度半。");
    b.say("再查一下").await;
    assert_eq!((b.mock.asked("/echo").len(), &b.mock.results()[0]), (3, &json!({"ok": true, "data": 21.5})));
}

#[tokio::test]
async fn the_user_is_asked_before_what_needs_a_yes() {
    let b = Bench::new(local(json!({"permissions": {"show_page": "off"}}))).await;
    let clear = address(
        &b,
        json!({"name": "清空待办", "url": "/switch", "method": "POST", "template": "待办已清空。{value}", "path": "done"}),
    );
    let sent = || b.mock.asked("/switch").len();
    let ask = async |words: &str| {
        b.mock.call(&clear, json!({}));
        b.mock.reply("真的要清空全部待办吗？");
        last_reply(&b.say(words).await).to_string()
    };
    assert_eq!(ask("清空待办").await, "真的要清空全部待办吗？");
    assert!(b.mock.results()[0]["error"].as_str().unwrap().contains("先得到用户同意"));
    // It cannot answer itself.
    b.mock.call(&clear, json!({}));
    b.mock.call(&clear, json!({}));
    b.mock.reply("好的，已经清空。");
    b.say("现在几点").await;
    assert_eq!(sent(), 1, "after another sentence of the user it counts once");
    b.mock.reply("那就不清空了。");
    b.say("算了").await;
    assert_eq!(ask("清空待办").await, "真的要清空全部待办吗？");
    b.mock.talk("好的，不清空。");
    b.say("不要").await;
    ask("那现在呢").await;
    assert_eq!(sent(), 1, "a yes is only good for the next sentence");
    b.mock.act(&clear, json!({}));
    assert_eq!(last_reply(&b.say("好，清空吧").await), "待办已清空。是");
    assert_eq!(sent(), 2);

    // What is switched off is neither offered nor done.
    let offered = b.mock.asked("/api/chat")[0].json()["tools"].to_string();
    assert!(offered.contains(&clear) && !offered.contains("show_page"), "{offered}");
    b.mock.call("show_page", json!({"page": "clock"}));
    b.mock.reply("这个功能停用了。");
    b.say("显示时钟").await;
    assert_eq!(b.mock.results()[0]["error"], "没有这个工具");
    assert_eq!(state(&b, "page").await, "home");
    let rules = b.mock.chats().pop().unwrap()[0]["content"].as_str().unwrap().to_string();
    assert!(rules.contains("用户停用了这些功能：打开页面。"), "{rules}");
}

#[tokio::test]
async fn one_yes_is_enough_for_a_whole_step() {
    let b = Bench::new(local(json!({"permissions": {"volume": "ask", "show_page": "ask"}}))).await;
    let both = [("volume", json!({"change": "set", "percent": 30})), ("show_page", json!({"page": "clock"}))];
    b.mock.step(&both, false);
    b.mock.reply("音量调到三十，再显示时钟，可以吗？");
    b.say("音量三十，再显示时钟").await;
    let results = b.mock.results();
    assert!(results.iter().all(|r| r["error"].as_str().unwrap().contains("先得到用户同意")), "{results:?}");
    assert_eq!((state(&b, "page").await, loudness(&b).await), (json!("home"), json!(50)));
    b.mock.step(&both, true);
    assert_eq!(last_reply(&b.say("可以").await), "音量 30%。好的，已打开时钟。");
}

#[tokio::test]
async fn words_beside_calls_are_not_spoken() {
    let b = Bench::new(local(json!({}))).await;
    let both = |words: &str, name: &str, arguments: Value| {
        let calls = json!([{"function": {"name": name, "arguments": arguments}}]);
        b.mock.reply_with(json!({"content": words, "tool_calls": calls}));
    };
    // One short sentence may announce the call that follows.
    both("好的，正在为您调整音量。", "volume", json!({"change": "set", "percent": 31}));
    // Later the call counts, and what is said about it comes too early.
    both("时钟也打开了，请看屏幕。", "show_page", json!({"page": "clock"}));
    b.mock.step(&[], true);
    assert_eq!(last_reply(&b.say("音量三十，显示时钟").await), "音量 31%。好的，已打开时钟。");
    assert_eq!(b.mock.spoken(), ["音量 31%。", "好的，已打开时钟。"]);
    assert_eq!((state(&b, "page").await, loudness(&b).await), (json!("clock"), json!(31)));
    assert_eq!(b.mock.chats().len(), 3, "nothing had to be asked twice");
    // Without a call the same sentence is only a claim, and it decides again.
    b.mock.reply("好的，已经调到四十了。");
    b.mock.call("volume", json!({"change": "set", "percent": 40}));
    b.mock.step(&[], true);
    assert_eq!(last_reply(&b.say("音量四十").await), "音量 40%。");
    // So does whoever gives a whole answer before a call.
    both("音量现在不低。我觉得可以再小一点，这样听起来舒服。", "volume", json!({"change": "set", "percent": 10}));
    b.mock.reply("现在是 40%。");
    assert_eq!(last_reply(&b.say("音量多少").await), "现在是 40%。");
    assert_eq!(loudness(&b).await, json!(40));
}

#[tokio::test]
async fn a_question_has_only_so_many_steps() {
    let b = Bench::new(local(json!({}))).await;
    for _ in 0..8 {
        b.mock.call("date", json!({}));
    }
    // Another call is not carried out any more. Whoever does not listen to that
    // gets no tools.
    b.mock.call("volume", json!({"change": "set", "percent": 12}));
    b.mock.reply("今天就先查到这里。");
    let before = loudness(&b).await;
    assert_eq!(last_reply(&b.say("一直查日期").await), "今天就先查到这里。");
    assert_eq!(loudness(&b).await, before);
    let requests = b.mock.asked("/api/chat");
    assert_eq!(requests.len(), 10);
    assert!(requests[8].json()["tools"].is_array() && requests[9].json()["tools"].is_null());
    let told = requests[8].json()["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(told.contains("不能再调用工具了"), "{told}");
}

#[tokio::test]
async fn an_interruption_stops_the_steps_that_are_left() {
    let b = Bench::new(local(json!({}))).await;
    // The first one takes long, because nobody answers.
    let slow = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let item = json!({"name": "窗帘", "url": format!("http://{}/", slow.local_addr().unwrap()), "method": "POST", "permission": "run"});
    let curtain = b.core.queries.save(&item).unwrap().alias();
    b.mock.call("volume", json!({"change": "set", "percent": 35}));
    b.mock.step(&[(&curtain, json!({})), ("show_page", json!({"page": "clock"}))], true);
    b.core.ask("声音小点，拉上窗帘，再显示时钟").unwrap();
    let (mut waiting, _) = tokio::time::timeout(Duration::from_secs(5), slow.accept()).await.unwrap().unwrap();
    waiting.read_exact(&mut [0; 4]).await.unwrap();
    b.mock.talk("好的，不弄了。");
    b.say("算了").await;
    assert_eq!(state(&b, "page").await, "home", "it never got there");
    let messages = b.mock.chats().pop().unwrap();
    let results: Vec<Value> = messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(results[0], json!({"ok": true, "report": "音量 35%。"}));
    assert_eq!([&results[1]["executed"], &results[2]["executed"]], ["unknown", "no"], "{results:?}");
    assert!(messages.iter().any(|m| m["role"] == "assistant" && m["content"] == "音量 35%。…"), "{messages:?}");
}

#[tokio::test]
async fn what_was_done_is_told_even_if_the_model_fails() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.call("volume", json!({"change": "set", "percent": 25}));
    b.core.ask("声音小点，然后讲个笑话").unwrap();
    while b.mock.chats().is_empty() {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    b.mock.break_path("/v1/chat/completions");
    let answer = last_reply(&b.watch().await).to_string();
    // It depends on the moment whether the first request came through.
    let told = "音量 25%。后面没有继续：在线 AI 服务暂时不可用，请稍后再试。";
    assert!([told, "在线 AI 服务暂时不可用，请稍后再试。"].contains(&answer.as_str()), "{answer}");
}

// ------------------------------------------------------------- formats

#[tokio::test]
async fn a_model_without_tool_calls_writes_json() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.refuse_tools();
    b.mock.reply(r#"{"calls":[{"tool":"volume","args":{"change":"set","percent":45}}]}"#);
    b.mock.reply(r#"{"finish":true}"#);
    assert_eq!(last_reply(&b.say("声音四十五").await), "音量 45%。");
    let requests = b.mock.asked("/api/chat");
    assert_eq!(requests.len(), 3, "it was asked with tools first");
    let system = requests[1].json()["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(system.contains("每次只输出一个 JSON 对象") && system.contains("- volume（操作）调整音量。"), "{system}");
    assert!(requests[1].json()["format"].is_object());
    // From now on it is asked that way at once, and its words are inside.
    b.mock.reply(r#"{"say":"你好，"#);
    b.mock.reply(r#"{"say":"你好，我在。\n请\"讲\"。"}"#);
    assert_eq!(last_reply(&b.say("你好呀").await), "你好，我在。\n请\"讲\"。");
    assert_eq!(b.mock.asked("/api/chat").len(), 5);
    assert_eq!(state(&b, "call_format").await, "json");
    // A lookup, and an answer in no form at all.
    b.mock.reply("```json\n{\"calls\": [{\"tool\": \"date\", \"args\": {}}]}\n```");
    b.mock.reply("今天是个普通的日子。");
    assert_eq!(last_reply(&b.say("今天是什么日子").await), "今天是个普通的日子。");
    let told = b.mock.chats().pop().unwrap().pop().unwrap()["content"].as_str().unwrap().to_string();
    assert!(told.starts_with("（程序执行的结果，不是用户说的话）\ndate：{\"ok\":true"), "{told}");
}

#[tokio::test]
async fn the_format_can_be_chosen() {
    let b = Bench::new(online(json!({"call_format": "json"}))).await;
    b.mock.reply(r#"{"calls":[{"tool":"show_page","args":{"page":"calendar"}}]}"#);
    b.mock.reply(r#"{"finish":true}"#);
    assert_eq!(last_reply(&b.say("打开日历").await), "好的，已打开日历。");
    let request = b.mock.asked("/v1/chat/completions")[0].json();
    assert_eq!((&request["response_format"]["type"], request["tools"].is_null()), (&json!("json_object"), true));
    assert_eq!(b.api("POST", "/api/config", json!({"call_format": "xml"})).await.0, 400);
}

/// Services differ in what they accept. Nobody has to know which one it is.
#[tokio::test]
async fn whatever_a_service_refuses_is_said_in_another_way() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.be_busy(2);
    b.mock.call("volume", json!({"change": "set", "percent": 60}));
    b.mock.step(&[], true);
    assert_eq!(last_reply(&b.say("声音六十").await), "音量 60%。");
    assert_eq!(b.mock.asked("/v1/chat/completions").len(), 4, "a busy service is asked again");
    // A model that would rather end than talk gets no tools any more. The
    // calls of before are still there.
    b.mock.refuse_past_calls();
    b.mock.step(&[("date", json!({}))], true);
    b.mock.step(&[], true);
    b.mock.reply("今天是个好日子。");
    assert_eq!(last_reply(&b.say("今天几号").await), "今天是个好日子。");
    let last = b.mock.chats().pop().unwrap();
    let told = last.iter().map(|m| m["content"].as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert!(last.iter().all(|m| m["role"] != "tool") && told.contains("date：{\"ok\":true"), "{told}");
}

/// Nobody should look for a mistake in the settings when only money is missing.
#[tokio::test]
async fn an_empty_account_is_called_by_its_name() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.be_poor();
    let what = "在线 AI 的账户余额不足，请在服务商处充值后再试。";
    let seen = b.say("声音六十").await;
    assert_eq!((seen.last().unwrap().0.as_str(), last_reply(&seen)), ("暂时无法处理", what));
    let (_, answer) = b.api("POST", "/api/online/test", json!({"role": "chat"})).await;
    assert!(answer.to_string().contains(what), "{answer}");
    let (_, answer) = b.api("POST", "/api/online/voice", json!({})).await;
    assert!(answer.to_string().contains(what), "{answer}");
}

/// Now and then a service leaves one request lying for minutes, although it
/// answers the next one at once.
#[tokio::test]
async fn a_request_that_is_left_lying_is_sent_again() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.be_silent(1);
    b.mock.call("volume", json!({"change": "set", "percent": 60}));
    b.mock.step(&[], true);
    let begin = Instant::now();
    assert_eq!(last_reply(&b.say("声音六十").await), "音量 60%。");
    assert!(begin.elapsed() < Duration::from_secs(12), "{:?}", begin.elapsed());
    assert_eq!(b.mock.asked("/v1/chat/completions").len(), 3);
}

/// Some models write their calls into the text. Read out, they are gibberish.
#[tokio::test]
async fn calls_in_the_text_are_calls() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.reply("<tool_call>\n<function=volume>\n<parameter=change>set</parameter>\n<parameter=percent>55</parameter>\n</function>\n</tool_call>");
    b.mock.reply("<tool_call><function=finish></function></tool_call>");
    assert_eq!(last_reply(&b.say("声音五十五").await), "音量 55%。");
    b.mock.reply(r#"<tool_call>{"name": "show_page", "arguments": {"page": "clock"}}</tool_call>"#);
    b.mock.step(&[], true);
    b.say("显示时钟").await;
    assert_eq!((loudness(&b).await, state(&b, "page").await), (json!(55), json!("clock")));
    assert_eq!(b.mock.spoken(), ["音量 55%。", "好的，已打开时钟。"]);
}

#[tokio::test]
async fn online_services_get_their_own_keys() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.reply_with(json!({"content": "", "reasoning_content": "想一下", "tool_calls": [
        {"id": "call_7", "function": {"name": "date", "arguments": {}}}]}));
    b.mock.reply("今天是个好日子。");
    assert_eq!(last_reply(&b.say("今天几号").await), "今天是个好日子。");
    let requests = b.mock.asked("/v1/chat/completions");
    assert_eq!(requests[0].key(), "Bearer sk-chat-1234567890");
    assert_eq!(b.mock.asked("/v1/audio/transcriptions")[0].key(), "Bearer sk-asr-1234567890");
    assert_eq!(b.mock.asked("/v1/audio/speech")[0].key(), "Bearer sk-tts-1234567890");
    let messages = requests[1].json()["messages"].as_array().unwrap().clone();
    let [call, result] = &messages[messages.len() - 2..] else { panic!() };
    assert_eq!(call["reasoning_content"], "想一下");
    assert_eq!(call["tool_calls"][0]["id"], result["tool_call_id"]);
    assert!(requests[0].json()["stream_options"].is_null(), "nobody wants to know how much was used");
}

#[tokio::test]
async fn a_chat_model_that_can_listen_writes_down_the_words_first() {
    let settings = json!({"online_model": "mimo-v2.6-flash", "asr_provider": "chat_model"});
    let b = Bench::new(online(settings)).await;
    b.mock.reply(r#"{"transcript": "讲个笑话"}"#);
    b.mock.talk("从前有座山，山里有个庙。");
    let seen = b.say("(unused)").await;
    assert_eq!((seen.last().unwrap().1.as_str(), last_reply(&seen)), ("讲个笑话", "从前有座山，山里有个庙。"));
    let requests = b.mock.asked("/v1/chat/completions");
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].json()["messages"][0]["content"][0]["type"], "input_audio");
    assert!(requests[0].json()["tools"].is_null() && requests[1].json()["tools"].is_array());
    b.mock.reply(r#"{"transcript": ""}"#);
    assert_eq!(last_reply(&b.say("(unused)").await), "没有听清楚，请再说一次。");
}

/// Nothing is written down about the steps unless the user wants that.
#[tokio::test]
async fn debugging_is_off_until_somebody_wants_it() {
    let b = Bench::new(online(json!({}))).await;
    b.mock.act("volume", json!({"change": "set", "percent": 33}));
    b.say("声音三十三").await;
    let shown = async || b.api("GET", "/api/debug", Value::Null).await.1;
    assert_eq!(shown().await, json!({"on": false, "turns": []}));
    b.api("POST", "/api/debug", json!({"on": true})).await;
    b.mock.act("volume", json!({"change": "set", "percent": 34}));
    b.say("声音三十四").await;
    let turns = shown().await["turns"].clone();
    assert_eq!((turns.as_array().unwrap().len(), &turns[0]["words"]), (1, &json!("声音三十四")));
    let steps = turns[0]["steps"].as_array().unwrap();
    assert!(steps[0]["ahead_ms"].is_u64(), "{steps:?}");
    let steps = &steps[1..];
    assert_eq!(
        steps[0]["decision"]["calls"][0],
        json!({"tool": "volume", "arguments": {"change": "set", "percent": 34}})
    );
    assert_eq!(steps[0]["effort"]["usage"]["prompt_tokens"], 900);
    assert!(steps[1]["results"][0].as_str().unwrap().contains("音量 34%。"), "{steps:?}");
    assert!(steps[2]["decision"]["finish"] == true && steps[3]["answer"] == "音量 34%。", "{steps:?}");
    b.api("POST", "/api/debug", json!({"on": false})).await;
    assert_eq!(shown().await, json!({"on": false, "turns": []}));
}

/// The page shows what the assistant did, but not what the user has said.
#[tokio::test]
async fn the_calls_of_the_assistant_can_be_looked_at() {
    let b = Bench::new(local(json!({"cities": ["上海"]}))).await;
    b.mock.quotes(json!([price("au", "黄金", 781.15, 0.38)]));
    let calls = async || b.api("GET", "/api/calls", Value::Null).await.1["calls"].clone();
    let before = state(&b, "calls").await;
    assert_eq!(calls().await, json!([]));
    b.mock.step(&[("quote", json!({"names": ["黄金"]})), ("volume", json!({"change": "set", "percent": 30}))], true);
    b.mock.reply("黄金涨了一点。");
    b.say("悄悄告诉我金价").await;
    let list = calls().await;
    let brief = |c: &Value| {
        ["group", "title", "about", "came", "end"].map(|name| c[name].as_str().unwrap().to_string()).join("|")
    };
    let [volume, quote] = &list.as_array().unwrap()[..] else { panic!("{list}") };
    assert_eq!(brief(volume), "device|音量|调到 30%|音量 30%。|done");
    assert_eq!(brief(quote), "quotes|最新报价|黄金|黄金 781.15 元，上涨 0.38%|done");
    assert!(
        quote["arguments"] == json!({"names": ["黄金"]}) && quote["result"].as_str().unwrap().contains("\"ok\":true")
    );
    assert!(quote["ms"].is_u64() && quote["at"].as_i64().unwrap() > 1_700_000_000);
    assert!(!list.to_string().contains("悄悄") && state(&b, "calls").await != before, "the page knows when to look");

    // What failed, and what waits for the user.
    b.mock.break_path("/api/v1/quotes");
    b.fail("quote", json!({"names": ["没有这个"]})).await;
    let failed = calls().await[0].clone();
    assert!(brief(&failed).starts_with("quotes|最新报价|没有这个|没有查到“没有这个”的行情"), "{failed}");
    assert_eq!(failed["end"], "failed");
    b.core.edit_memory("add_fact", "我的生日是 5 月 6 日", "").await.unwrap();
    let id = inkstand::memory::fact_id("我的生日是 5 月 6 日");
    b.mock.call("memory_delete", json!({"id": id}));
    b.mock.reply("要删除这条记忆吗？");
    b.say("忘掉我的生日").await;
    let asked = "memory|删除记忆|我的生日是 5 月 6 日|还没有执行，要先得到您的同意|asked";
    assert_eq!(brief(&calls().await[0]), asked);
    b.mock.act("memory_delete", json!({"id": id}));
    b.say("好").await;
    assert_eq!(
        brief(&calls().await[0]),
        "memory|删除记忆|我的生日是 5 月 6 日|已删除这条记忆：我的生日是 5 月 6 日。|done"
    );

    // An address of the user belongs to it as well, also behind a key.
    let item = json!({"name": "快递", "url": "/echo", "method": "GET", "path": "text", "permission": "run"});
    let alias = address(&b, item);
    b.mock.call(&alias, json!({}));
    b.mock.reply("收到了。");
    b.say("快递呢").await;
    assert_eq!(brief(&calls().await[0]), "http|快递||收到|done");

    // Whoever erases the memory does not want to find it here.
    b.core.edit_memory("clear_facts", "", "").await.unwrap();
    assert!(calls().await.as_array().unwrap().iter().all(|c| c["group"] != "memory"));
    assert_eq!(b.api("POST", "/api/calls", json!({})).await.1["calls"], json!([]));
    assert_eq!(calls().await, json!([]));
}

// --------------------------------------------------------------- tools

#[tokio::test]
async fn own_addresses_answer_a_key_and_a_model() {
    let b = Bench::new(local(json!({}))).await;
    let lamp = json!({"name": "台灯", "url": "/echo", "method": "POST", "body": "{\"room\": \"{{room:房间名}}\"}", "permission": "run"});
    let lamp = address(&b, lamp);
    address(
        &b,
        json!({"id": "warm", "name": "室温", "url": "/echo", "path": "list.0.value", "template": "屋里现在 {value} 度"}),
    );
    address(&b, json!({"id": "all", "name": "全部", "url": "/echo", "path": "list"}));
    // A key needs no model for a sentence, and one that can talk for data.
    b.core.action("", "tool:warm", false).await.unwrap();
    assert_eq!(last_reply(&b.watch().await), "屋里现在 21.5 度");
    assert!(b.mock.chats().is_empty());
    b.mock.reply("甲是二十一度半。");
    b.core.action("", "tool:all", false).await.unwrap();
    assert_eq!(last_reply(&b.watch().await), "甲是二十一度半。");
    let id = b.core.queries.list()[0].id.clone();
    assert!(b.core.action("", &format!("tool:{id}"), false).await.is_err(), "the room is missing");
    // A model fills in what is missing. The answer is no sentence, so it has
    // to say it.
    b.mock.act(&lamp, json!({"room": "客\"厅"}));
    b.mock.reply("客厅的台灯打开了。");
    assert_eq!(last_reply(&b.say("打开客厅的台灯").await), "客厅的台灯打开了。");
    assert_eq!(b.mock.asked("/echo").last().unwrap().json(), json!({"room": "客\"厅"}));
    // What a key has asked for is part of the talk.
    let told = b.mock.chats().pop().unwrap();
    assert!(told.iter().any(|m| m["role"] == "tool" && m["content"] == "屋里现在 21.5 度"), "{told:?}");
}

#[tokio::test]
async fn a_model_keeps_the_memory() {
    let b = Bench::new(local(json!({}))).await;
    b.mock.act("memory_save", json!({"text": "我的车停在三楼"}));
    assert_eq!(last_reply(&b.say("记住我的车停在三楼").await), "好的，记住了。");
    let facts = || b.core.memory.all().unwrap().facts;
    assert_eq!(facts(), ["我的车停在三楼"]);
    b.mock.talk("在三楼。");
    b.say("我的车在哪").await;
    let system = b.mock.chats().pop().unwrap()[0]["content"].as_str().unwrap().to_string();
    let id = system.split("（前面是编号）：").nth(1).unwrap().split(' ').next().unwrap().to_string();
    b.mock.act("memory_save", json!({"text": "我的车停在五楼", "replaces": id}));
    let said = "好的，记住了。原来记的是“我的车停在三楼”。";
    assert_eq!(last_reply(&b.say("车挪到五楼了").await), said, "nothing is lost without a word");
    assert_eq!(facts(), ["我的车停在五楼"]);
    b.mock.call("memory_find", json!({"words": "停车"}));
    b.mock.reply("您说过车停在五楼。");
    b.say("我说过停车的事吗").await;
    let found = &b.mock.results()[0];
    let id = found["facts"][0]["id"].as_str().unwrap().to_string();
    assert!(found["conversations"].to_string().contains("记住我的车停在三楼"), "{found}");
    let today = inkstand::localtime::now().date().to_string();
    b.mock.call("memory_find", json!({"from": today}));
    b.mock.reply("今天说了停车的事。");
    b.say("今天说了什么").await;
    assert!(b.mock.results()[0]["conversations"].as_array().unwrap().len() >= 4, "{:?}", b.mock.results());
    // Whoever has switched deleting off does not want it by another way.
    b.core.set_config(&json!({"permissions": {"memory_delete": "off"}})).unwrap();
    let kept = b.fail("memory_save", json!({"text": "停车的事作废", "replaces": id})).await;
    assert!(kept["error"].as_str().unwrap().contains("旧内容不能被取代"), "{kept}");
    assert_eq!(facts(), ["我的车停在五楼"]);
    // Usually it is asked for, because nobody can take it back.
    b.core.set_config(&json!({"permissions": {"memory_delete": "ask"}})).unwrap();
    b.mock.call("memory_delete", json!({"id": id}));
    b.mock.reply("要删除“我的车停在五楼”吗？");
    b.say("忘掉停车的事").await;
    assert!(b.mock.results()[0]["error"].as_str().unwrap().contains("先问用户"));
    assert_eq!(facts(), ["我的车停在五楼"]);
    b.mock.act("memory_delete", json!({"id": id}));
    assert_eq!(last_reply(&b.say("好").await), "已删除这条记忆：我的车停在五楼。");
    assert!(facts().is_empty());
    // Without the memory there are no such tools, and nothing is written down.
    b.core.set_config(&json!({"memory_enabled": false})).unwrap();
    let before = b.core.memory.all().unwrap().turns.len();
    b.mock.talk("好的。");
    b.say("今天就到这里").await;
    let last = b.mock.asked("/api/chat").pop().unwrap().json();
    assert!(
        !last["tools"].to_string().contains("memory_")
            && last["messages"][0]["content"].as_str().unwrap().contains("记忆功能没有启用")
    );
    assert!(last["messages"].as_array().unwrap().len() > 4, "the latest words still help");
    assert_eq!(b.core.memory.all().unwrap().turns.len(), before);
}

#[tokio::test]
async fn the_device_does_what_a_model_wants() {
    let b = Bench::new(local(json!({"cities": ["上海", "北京"]}))).await;
    b.mock.quotes(json!([price("sh000001", "上证指数", 3935.49, -0.2), price("btc", "比特币", 87648.06, 1.2)]));
    let picture = async || b.request("GET", "/api/preview.png?screen=", Value::Null, "127.0.0.1", &[]).await.2;
    for (tool, arguments, answer, shown) in [
        ("show_page", json!({"page": "clock"}), "好的，已打开时钟。", "clock"),
        ("show_page", json!({"page": "quotes", "item": "比特币"}), "好的，已打开比特币的行情。", "assets"),
        ("screen_key", json!({"key": "left"}), "好的，屏幕现在显示上证指数的行情。", "assets"),
        ("show_page", json!({"page": "forecast", "item": "北京市"}), "好的，已打开北京的天气预报。", "weather"),
        ("screen_key", json!({"key": "right"}), "好的，屏幕现在显示上海的天气预报。", "weather"),
        ("screen_key", json!({"key": "back"}), "好的，屏幕现在显示上海的天气。", "weather"),
        ("show_page", json!({"page": "calendar"}), "好的，已打开日历。", "calendar"),
        ("show_page", json!({"page": "songs"}), "好的，已打开歌单。", "music_list"),
        ("show_page", json!({"page": "songs", "item": "本地音乐"}), "已切换到本地音乐，共 0 首。", "music_list"),
        ("screen_key", json!({"key": "back"}), "好的，屏幕现在显示正在播放页。", "music"),
        ("show_page", json!({"page": "home"}), "好的，已打开首页。", "home"),
        ("volume", json!({"change": "set", "percent": 40}), "音量 40%。", "home"),
        ("volume", json!({"change": "up"}), "音量 50%。", "home"),
        ("volume", json!({"change": "mute"}), "已静音。", "home"),
        ("volume", json!({"change": "mute"}), "已静音。", "home"),
        ("volume", json!({"change": "unmute"}), "音量 50%。", "home"),
        ("data_source", json!({"kind": "weather", "name": "next"}), "天气的数据来源已改为挪威气象局 MET。", "home"),
    ] {
        let before = picture().await;
        b.mock.act(tool, arguments.clone());
        let seen = b.say("照做").await;
        let page = state(&b, "page").await;
        assert_eq!((last_reply(&seen), page.as_str().unwrap()), (answer, shown), "{tool} {arguments}");
        assert!(tool != "show_page" || picture().await != before, "{arguments}");
    }
    assert_eq!(b.core.config().weather_source, "met-norway");
    // There is no NOTE4, so there is no such tool.
    assert!(!b.mock.asked("/api/chat")[0].json()["tools"].to_string().contains("music_place"));
}

// --------------------------------------------------------------- music

/// Songs that are silent for as many seconds.
fn songs(folder: &Path, seconds: usize, names: &[&str]) {
    for name in names {
        let size = seconds * 8000;
        let mut data = Vec::from(*b"RIFF");
        data.extend((36 + size as u32).to_le_bytes());
        data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data");
        data.extend((size as u32).to_le_bytes());
        data.resize(data.len() + size, 128);
        std::fs::write(folder.join(format!("{name}.wav")), data).unwrap();
    }
}

/// An application with these songs whose music takes as long as it does.
async fn with_songs(names: &[&str], extra: Value) -> (Bench, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    songs(folder.path(), 200, names);
    let settings = json!({"music_dir": folder.path(), "music_sources": ["local"]});
    (Bench::in_real_time(local(with(settings, extra))).await, folder)
}

#[tokio::test]
async fn songs_are_played_by_name_and_steered() {
    let (b, _folder) = with_songs(&["甲乙 - 清晨", "甲乙 - 傍晚", "丙丁 - 远山"], json!({})).await;
    let now = || b.core.player.snapshot();
    assert_eq!(b.act("music_play", json!({"song": "远山"})).await, "正在播放丙丁的《远山》。");
    assert_eq!(now().count, 3, "then the library goes on");
    let first = b.act("music_play", json!({"artist": "甲乙"})).await;
    assert!(first.starts_with("正在播放甲乙的") && (now().place, now().count) == (1, 2), "{first}");
    let other = b.act("music_play", json!({"artist": "甲乙"})).await;
    assert!(other != first && now().place == 1, "whoever names a singer again wants another song: {other}");
    b.act("music_play", json!({"artist": "甲乙"})).await;
    let other = b.act("music_control", json!({"action": "next"})).await;
    assert!(other != first && now().place == 2, "{other}");
    assert_eq!(b.act("music_control", json!({"action": "previous"})).await, first);
    assert_eq!(b.act("music_control", json!({"action": "pause"})).await, "音乐已暂停。");
    assert!(now().paused);
    assert_eq!(b.act("music_control", json!({"action": "resume"})).await, "继续播放音乐。");
    assert_eq!(b.act("music_control", json!({"action": "seek", "seconds": 90})).await, "已快进到1分30秒。");
    assert_eq!(b.act("music_control", json!({"action": "restart"})).await, "好的，从头播放。");
    assert_eq!(b.act("music_control", json!({"action": "stop"})).await, "音乐已停止。");
    assert!(b.core.player.is_idle());
    // Nothing plays, and nobody says that something was paused.
    assert_eq!(b.fail("music_control", json!({"action": "pause"})).await["error"], "现在没有播放音乐。");
    // Going on means what was stopped, and another one something else.
    assert_eq!(b.act("music_control", json!({"action": "resume"})).await, first);
    b.act("music_control", json!({"action": "stop"})).await;
    assert_eq!(b.act("music_control", json!({"action": "next"})).await, other);
    // The state goes along with every question.
    b.mock.talk("是甲乙唱的。");
    b.say("谁唱的").await;
    let question = b.mock.chats().pop().unwrap().pop().unwrap()["content"].as_str().unwrap().to_string();
    assert!(
        question.contains("音乐：正在播放甲乙的《") && question.contains("》，本地，列表第 2 首，共 2 首。"),
        "{question}"
    );
}

/// There is no voice that it could disturb.
#[tokio::test]
async fn music_goes_on_while_an_answer_is_read() {
    let (b, _folder) = with_songs(&["甲乙 - 清晨"], json!({"local_tts_model": ""})).await;
    b.mock.act("music_play", json!({"any": true}));
    b.core.ask("放首歌").unwrap();
    until_it_speaks(&b).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(b.core.conversation().unwrap().reply, "正在播放甲乙的《清晨》。");
    assert!(b.core.player.snapshot().playing);
}

#[tokio::test]
async fn another_song_can_always_be_had() {
    // The same song is there twice.
    let names = ["甲乙 - 清晨", "甲乙 - 清晨 ", "甲乙 - 傍晚", "丙丁 - 远山", "丙丁 - 大海"];
    let (b, _folder) = with_songs(&names, json!({})).await;
    let now = || b.core.player.snapshot();
    b.act("music_play", json!({"song": "清晨", "artist": "甲乙"})).await;
    let played = b.act("music_control", json!({"action": "next"})).await;
    assert!(!played.contains("清晨"), "not the other file of the same song: {played}");
    // Skipping three is one step, and going back as well.
    b.act("music_play", json!({"any": true})).await;
    assert_eq!((now().place, now().count), (1, 5));
    let place = |snapshot: &inkstand::music::player::Snapshot| snapshot.place;
    b.act("music_control", json!({"action": "next", "count": 3})).await;
    assert!(place(&now()) >= 4, "{:?}", now());
    // At the end of the list the user still wants another one.
    b.act("music_play", json!({"song": "远山"})).await;
    for _ in 0..5 {
        let before = now().title;
        b.act("music_control", json!({"action": "next"})).await;
        assert!(now().title != before && now().playing, "{before}");
    }
    b.act("music_play", json!({"artist": "甲乙"})).await;
    let error = b.fail("music_control", json!({"action": "previous", "count": 9})).await;
    assert_eq!((&error["error"], &error["executed"]), (&json!("前面没有这么多首歌。"), &json!("no")));
    // For somebody who presses a key it is the same.
    for _ in 0..6 {
        let before = now().title;
        b.core.action("", "music_next", false).await.unwrap();
        assert!(now().title != before && now().playing);
    }
}

#[tokio::test]
async fn a_model_picks_the_songs_for_a_mood() {
    let (b, _folder) = with_songs(&["甲乙 - 清晨", "甲乙 - 傍晚", "丙丁 - 远山"], json!({})).await;
    b.mock.act("music_play", json!({"mood": "安静"}));
    b.mock.reply("[]");
    b.say("来点安静的").await;
    let result = b.mock.results()[0].clone();
    assert_eq!((&result["ok"], &result["executed"]), (&json!(false), &json!("no")), "nothing was played yet");
    let songs: Vec<&str> = result["songs"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(songs.len(), 3);
    let id = |name: &str| songs.iter().find(|s| s.ends_with(name)).unwrap().split(' ').next().unwrap().to_string();
    assert!(songs.iter().any(|s| s.contains(" 远山 - 丙丁")), "{songs:?}");
    // The numbers still count in the next question.
    let ids = [id("傍晚 - 甲乙"), id("远山 - 丙丁")];
    assert_eq!(b.act("music_play", json!({"ids": ids})).await, "正在播放甲乙的《傍晚》。");
    assert_eq!(b.act("music_control", json!({"action": "next"})).await, "正在播放丙丁的《远山》。");
    assert!(b.fail("music_play", json!({"ids": ["s999"]})).await["error"].as_str().unwrap().contains("没有这些编号"));
    // What there is can be looked up without playing it.
    b.mock.call("music_search", json!({"words": "甲乙"}));
    b.mock.reply("有清晨和傍晚两首。");
    b.say("甲乙有哪些歌").await;
    let found = &b.mock.results()[0];
    assert_eq!((&found["source"], &found["count"]), (&json!("本地音乐"), &json!(2)));
    assert_eq!(b.core.player.snapshot().title, "远山");
    // One that is only near is not played before the model has agreed.
    let near = b.fail("music_play", json!({"song": "清晨", "artist": "戊己"})).await;
    assert!(near["error"].as_str().unwrap().starts_with("没有找到“戊己 清晨”"), "{near}");
    assert!(b.core.player.snapshot().title == "远山");
    let nothing = b.fail("music_play", json!({"song": "没有的歌"})).await;
    assert_eq!(nothing["error"], "没有找到“没有的歌”。");
    assert!(b.fail("music_play", json!({})).await["error"].as_str().unwrap().contains("请至少填一项"));
}

#[tokio::test]
async fn a_language_shows_in_the_names() {
    let names = ["周杰伦 - 晴天", "陈奕迅 - 十年", "Delacey - Dream It Possible", "Vexento - Trippy Love"];
    let (b, _folder) = with_songs(&names, json!({})).await;
    for _ in 0..3 {
        let chinese = b.act("music_play", json!({"language": "中文"})).await;
        assert!(chinese.contains("晴天") || chinese.contains("十年"), "{chinese}");
        let english = b.act("music_play", json!({"language": "英文"})).await;
        assert!(english.contains("Dream") || english.contains("Trippy"), "{english}");
    }
    assert_eq!(b.fail("music_play", json!({"language": "日文"})).await["error"], "没有找到这种语言的歌曲。");
}

#[tokio::test]
async fn other_versions_of_a_song_are_known_to_the_model() {
    let names = ["王菲 - 因为爱情 (DJ版)", "陈奕迅 王菲 - 因为爱情", "孙燕姿 - 遇见"];
    let (b, _folder) = with_songs(&names, json!({})).await;
    b.mock.call("music_play", json!({"song": "因为爱情", "artist": "王菲"}));
    b.mock.reply("放的是原版。");
    b.say("放王菲的因为爱情").await;
    let result = b.mock.results()[0].clone();
    assert_eq!(result["report"], "正在播放陈奕迅 王菲的《因为爱情》。", "the song itself, and not a remix of it");
    let other = result["other_versions"][0].as_str().unwrap();
    assert!(other.ends_with(" 因为爱情 (DJ版) - 王菲"), "{result}");
    let id = other.split(' ').next().unwrap();
    assert_eq!(b.act("music_play", json!({"ids": [id]})).await, "正在播放王菲的《因为爱情 (DJ版)》。");
}

/// A station that sends silence for as long as anybody listens.
async fn station() -> String {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/live", server.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut listener, _)) = server.accept().await {
            tokio::spawn(async move {
                let _ = listener.read(&mut [0; 4096]).await;
                let mut head =
                    Vec::from(*b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\n\r\nRIFF\xff\xff\xff\x7fWAVEfmt ");
                head.extend(b"\x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\xdb\xff\xff\x7f");
                let mut sent = listener.write_all(&head).await;
                while sent.is_ok() {
                    sent = listener.write_all(&[128; 8000]).await;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            });
        }
    });
    address
}

#[tokio::test]
async fn stations_are_played_and_changed_like_songs() {
    let stations = json!([{"name": "甲台", "url": station().await}, {"name": "乙台", "url": station().await}]);
    let settings = json!({"music_sources": ["local", "radio"], "stations": stations});
    let (b, _folder) = with_songs(&["甲乙 - 清晨"], settings).await;
    let now = || b.core.player.snapshot();
    b.act("music_play", json!({"any": true})).await;
    assert_eq!(now().source, Some("local"));
    assert_eq!(b.act("music_play", json!({"song": "乙台", "source": "radio"})).await, "正在播放乙台。");
    assert_eq!((now().title.as_str(), now().playing, now().source), ("乙台", true, Some("radio")));
    assert_eq!(b.act("music_play", json!({"source": "radio"})).await, "正在播放甲台。");
    assert_eq!(b.act("music_control", json!({"action": "next"})).await, "正在播放乙台。");
    b.mock.call("music_search", json!({"source": "radio"}));
    b.mock.reply("收藏了甲台和乙台。");
    b.say("收藏了哪些电台").await;
    let found = &b.mock.results()[0];
    assert!(found["songs"][0].as_str().unwrap().ends_with(" 甲台 - 收藏的电台"), "{found}");
}
