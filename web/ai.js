'use strict';
// The services that answer, listen and speak, and how they should do it. The
// services are the only settings with a button for saving, because address,
// key and model belong together.

// Known models are only offered where a service does not list its own; nothing
// is chosen for the user. Without `asr` or `tts` a service cannot do that.
const providers = [
  {id: 'mimo', name: '小米 MiMo', url: 'https://api.xiaomimimo.com/v1', chat: 'mimo-v2.6-flash', asr: 'mimo-v2.5-asr', tts: 'mimo-v2.5-tts',
    voice: 'mimo_default', hint: '使用小米 MiMo 开放平台的按量计费 API 密钥。'},
  {id: 'deepseek', name: 'DeepSeek', url: 'https://api.deepseek.com', chat: 'deepseek-flash'},
  {id: 'qwen', name: '阿里云百炼 · 通义千问', url: 'https://dashscope.aliyuncs.com/compatible-mode/v1', chat: 'qwen-plus',
    hint: '默认为北京地域，其他地域请选择“自定义”。'},
  {id: 'glm', name: '智谱 GLM', url: 'https://open.bigmodel.cn/api/paas/v4', chat: 'glm-4.7'},
  {id: 'kimi', name: '月之暗面 Kimi', url: 'https://api.moonshot.cn/v1', chat: 'kimi-k3.1-pro'},
  {id: 'doubao', name: '火山方舟 · 豆包', url: 'https://ark.cn-beijing.volces.com/api/v3', chat: '',
    hint: '填写已开通的模型 ID，或自己的 ep- 推理接入点。'},
  {id: 'minimax', name: 'MiniMax', url: 'https://api.minimax.cn/v1', chat: 'MiniMax-M4'},
  {id: 'siliconflow', name: '硅基流动', url: 'https://api.siliconflow.cn/v1', chat: '', asr: 'FunAudioLLM/SenseVoiceSmall',
    tts: 'FunAudioLLM/CosyVoice2-0.5B', voice: 'FunAudioLLM/CosyVoice2-0.5B:alex'},
  {id: 'hunyuan', name: '腾讯混元', url: 'https://api.hunyuan.cloud.tencent.com/v1', chat: 'hunyuan-turbos-latest'},
  {id: 'qianfan', name: '百度智能云千帆', url: 'https://qianfan.baidubce.com/v2', chat: ''},
  {id: 'spark', name: '讯飞星火', url: 'https://spark-api-open.xf-yun.com/v1', chat: 'generalv3.5', hint: '密钥填写讯飞 HTTP 服务的 APIPassword。'},
  {id: 'step', name: '阶跃星辰', url: 'https://api.stepfun.com/v1', chat: ''},
  {id: 'modelscope', name: '魔搭 ModelScope', url: 'https://api-inference.modelscope.cn/v1', chat: ''},
  {id: 'openai', name: 'OpenAI', url: 'https://api.openai.com/v1', chat: 'gpt-4o-mini', asr: 'whisper-1', tts: 'tts-1', voice: 'alloy'},
  {id: 'gemini', name: 'Google Gemini', url: 'https://generativelanguage.googleapis.com/v1beta/openai', chat: ''},
  {id: 'claude', name: 'Anthropic Claude', url: 'https://api.anthropic.com/v1', chat: '',
    hint: '使用 OpenAI 兼容模式。读不到模型列表时，请直接填写模型 ID。'},
  {id: 'xai', name: 'xAI Grok', url: 'https://api.x.ai/v1', chat: ''},
  {id: 'mistral', name: 'Mistral AI', url: 'https://api.mistral.ai/v1', chat: 'mistral-large-latest'},
  {id: 'groq', name: 'Groq', url: 'https://api.groq.com/openai/v1', chat: 'openai/gpt-oss-20b', asr: 'whisper-large-v3'},
  {id: 'router', name: 'OpenRouter', url: 'https://openrouter.ai/api/v1', chat: ''},
  {id: 'together', name: 'Together AI', url: 'https://api.together.ai/v1', chat: ''},
  {id: 'nvidia', name: 'NVIDIA NIM', url: 'https://integrate.api.nvidia.com/v1', chat: ''},
  {id: 'fireworks', name: 'Fireworks AI', url: 'https://api.fireworks.ai/inference/v1', chat: ''},
  {id: 'perplexity', name: 'Perplexity Sonar', url: 'https://api.perplexity.ai', chat: 'sonar'},
  {id: 'cohere', name: 'Cohere', url: 'https://api.cohere.ai/compatibility/v1', chat: 'command-a-plus-05-2026'},
  {id: 'cerebras', name: 'Cerebras', url: 'https://api.cerebras.ai/v1', chat: ''},
  {id: 'zai', name: 'Z.ai · 智谱国际', url: 'https://api.z.ai/api/paas/v4', chat: ''},
  {id: 'kimi-global', name: 'Kimi 国际', url: 'https://api.moonshot.ai/v1', chat: 'kimi-k3.1-pro'},
  {id: 'siliconflow-global', name: 'SiliconFlow 国际', url: 'https://api.siliconflow.com/v1', chat: '', asr: 'FunAudioLLM/SenseVoiceSmall',
    tts: 'FunAudioLLM/CosyVoice2-0.5B', voice: 'FunAudioLLM/CosyVoice2-0.5B:alex'},
];
/** Voices that come with models, as their makers list them. */
const cosyVoices = {
  alex: '沉稳男声', benjamin: '低沉男声', charles: '磁性男声', david: '欢快男声',
  anna: '沉稳女声', bella: '激情女声', claire: '温柔女声', diana: '欢快女声',
};
const voices = [
  [/^mimo-/i, [['mimo_default', '默认'], ['冰糖', '中文女声'], ['茉莉', '中文女声'], ['苏打', '中文男声'], ['白桦', '中文男声'],
    ['Mia', '英文女声'], ['Chloe', '英文女声'], ['Milo', '英文男声'], ['Dean', '英文男声']]],
  [/cosyvoice2/i, Object.entries(cosyVoices).map(([name, about]) => [`FunAudioLLM/CosyVoice2-0.5B:${name}`, about])],
  [/^tts-1|^gpt-4o.*tts/i, ['alloy', 'ash', 'coral', 'echo', 'fable', 'nova', 'onyx', 'sage', 'shimmer'].map(name => [name])],
];
const roles = {
  chat: {title: '对话模型', prefix: 'online', field: 'ai_provider', local: 'text_model'},
  asr: {title: '语音识别', prefix: 'online_asr', field: 'asr_provider', local: 'local_asr_model'},
  tts: {title: '语音合成', prefix: 'online_tts', field: 'tts_provider', local: 'local_tts_model'},
};
const plainUrl = url => url.trim().replace(/\/+$/, '');
const providerOf = url => providers.find(p => p.url === plainUrl(url));
/** Services as they are being edited; null while nothing was changed. */
let draft = null, typedKeys = {}, ownAddress = {}, modelLists = {}, aiRole = 'chat', usualPrompt = '', traces = null, aiTalk = false;
/** What was chosen for an address, for whoever only looks around and returns. */
const chosenAt = {};

/** `auto` follows the service of the conversation. */
function fromConfig(c) {
  const pick = {};
  for (const {field, prefix} of Object.values(roles)) for (const f of [field, prefix + '_model', prefix + '_base_url']) pick[f] = c[f];
  for (const f of ['online_voice', 'ollama_url', 'text_model', 'local_asr_model', 'local_tts_model', 'local_voice', 'call_format']) pick[f] = c[f];
  const shared = c.ai_provider === 'online' && c.online_audio;
  for (const f of ['asr_provider', 'tts_provider']) if (pick[f] === 'auto') pick[f] = shared ? 'chat' : 'local';
  return pick;
}
const services = () => draft || fromConfig(state.config);
/** Which address a role uses: its own or that of the conversation. */
const slotOf = (d, role) => role !== 'chat' && ['chat', 'chat_model'].includes(d[roles[role].field]) ? 'chat' : role;

const addressOf = (d, role) => plainUrl(d[roles[slotOf(d, role)].prefix + '_base_url']);
/** The model of a role, wherever it runs; empty if none is chosen. */
function modelOf(d, role) {
  const {field, prefix, local} = roles[role], source = d[field];
  return source === 'local' ? d[local] : source === 'chat_model' ? d.online_model : d[prefix + '_model'];
}

function edit(change) {
  const before = services(), after = {...before, ...change};
  if (after.ai_provider === 'local') {
    for (const {field} of [roles.asr, roles.tts]) if (['chat', 'chat_model'].includes(after[field])) after[field] = 'local';
  }
  // A model belongs to the service that has it, and a voice to the model.
  for (const [role, {prefix}] of Object.entries(roles)) {
    const from = addressOf(before, role), to = addressOf(after, role), names = [prefix + '_model'];
    if (from === to) continue;
    if (role === 'tts') names.push('online_voice');
    chosenAt[role + from] = names.map(name => before[name]);
    names.forEach((name, i) => { after[name] = chosenAt[role + to]?.[i] || ''; });
  }
  draft = after;
  pages.ai.services(true);
}

// ------------------------------------------------------------------ fields

/** A field of the services. Every letter is kept, see `ai-typed`. */
const editable = (name, d) => `data-input="ai-typed" data-change="ai-field" data-name="${name}" value="${esc(d[name])}"`;
/** The models of the service a role uses, or of the own server. */
const modelField = (d, role, own = false) => {
  const name = own ? roles[role].local : roles[role].prefix + '_model';
  return `<label class="field"><span>模型</span><span class="line">
    ${chooser('models', `${editable(name, d)} data-models="${role}" ${own ? 'data-own' : ''} placeholder="点击选择模型"`)}
    ${small('RefreshCw', '重新读取模型列表', 'ai-models')}</span></label>`;
};
function onlineFields(d, role) {
  const {prefix} = roles[role], url = d[prefix + '_base_url'], known = providerOf(url);
  const list = providers.filter(p => role === 'chat' || p[role]);
  const chosen = list.includes(known) ? known.id : url || ownAddress[role] ? 'own' : '';
  const names = [...(chosen ? [] : [['', '请选择服务商']]), ...list.map(p => [p.id, p.name]), ['own', '自定义…']];
  const service = `<label class="field"><span>服务商</span>
    <select data-change="ai-provider" data-role="${role}">${options(names, chosen)}</select></label>`;
  if (!chosen) return service;
  const saved = state[prefix + '_key_configured'] && plainUrl(url) === state.config[prefix + '_base_url'];
  return `${service}
    ${chosen === 'own' ? `<label class="field"><span>接口地址</span>
      <input ${editable(prefix + '_base_url', d)} placeholder="https://…/v1" spellcheck="false"></label>` : ''}
    <label class="field"><span>API 密钥</span>
      <input class="secret" spellcheck="false" data-input="ai-key" data-role="${role}" value="${esc(typedKeys[role] || '')}" autocomplete="off"
        placeholder="${saved ? '已保存，留空则不变' : '粘贴服务商提供的密钥'}">${known?.hint ? `<small>${known.hint}</small>` : ''}</label>
    ${modelField(d, role)}`;
}
const localFields = (d, role) =>
  `<label class="field"><span>Ollama 服务地址</span><input ${editable('ollama_url', d)} spellcheck="false"></label>${modelField(d, role, true)}`;
/** Models that share the service of the conversation. */
const sharedFields = (d, role) => d.online_base_url ? modelField(d, role) : '<p class="note">请先在“对话模型”中选择服务商。</p>';
/** Only a model has voices to choose from. */
const voiceName = d => d.tts_provider === 'local' ? 'local_voice' : 'online_voice';
const voiceField = d => !modelOf(d, 'tts') ? ''
  : `<label class="field"><span>音色</span>${chooser('voices', `${editable(voiceName(d), d)} placeholder="模型默认的音色"`)}</label>`;
const contextField = () => `<label class="field"><span>上下文长度</span><select data-change="number" data-name="local_context">
  ${options(['8192', '16384', '32768'].map(n => [n, n + ' tokens']), String(state.config.local_context))}</select></label>`;
const formats = [['auto', '自动（推荐）'], ['native', '原生工具调用'], ['json', 'JSON']];
/** Hardly anybody has to choose this, so it is folded away unless somebody did. */
const formatField = d => `<details class="more" ${d.call_format === 'auto' ? '' : 'open'}><summary>高级：工具调用格式</summary>
  <label class="field"><select data-change="ai-field" data-name="call_format" aria-label="工具调用格式">
    ${options(formats, d.call_format)}</select><small>${state.call_format === 'json' && !draft ? '当前使用 JSON 格式，多步任务的准确率略低。'
    : '自动选择模型支持的格式'}</small></label></details>`;
const choices = (role, list, value) => `<div class="choices" role="radiogroup" aria-label="${roles[role].title}">${list.map(([id, title, text]) =>
  `<button type="button" role="radio" aria-checked="${id === value}" data-act="ai-source" data-role="${role}" data-id="${id}">
    <strong>${title}</strong><small>${text}</small></button>`).join('')}</div>`;

/** What models are for, by their names. It only decides about their order. */
const madeFor = {
  asr: /asr|whisper|transcri|sensevoice|paraformer|\bstt/i,
  tts: /tts|cosyvoice|speech/i,
  others: /embed|rerank|\bbge|moderation|image|dall-e|sora|seedream|seedance|flux|kolors|diffusion|video|wanx/i,
};
/** The same for models on the own server, which says what they can do. */
const ability = {chat: ['tools', '不支持工具调用'], asr: ['audio', '不能识别语音'], tts: ['speech', '不能合成语音']};
/** Models that need more than a text and the name of a voice. */
const unusable = name => /voice-?clone/i.test(name) ? '需要录音样本，不支持' : /voice-?design/i.test(name) ? '需要音色描述，不支持' : '';
/** The models of the service a role uses, asked for once per address and key. */
async function modelsOf(role, own, refresh) {
  const d = services(), slot = own ? 'local' : slotOf(d, role);
  const body = own ? {role: 'local', base_url: d.ollama_url}
    : {role: slot, base_url: d[roles[slot].prefix + '_base_url'], api_key: typedKeys[slot] || ''};
  const from = JSON.stringify(body);
  if (refresh || modelLists[slot]?.from !== from) modelLists[slot] = {from, ...await post('/api/online/models', body)};
  return modelLists[slot];
}
lists.models = async (field, refresh) => {
  const role = field.dataset.models, own = 'own' in field.dataset, known = !own && providerOf(addressOf(services(), role))?.[role];
  let answer;
  try { answer = await modelsOf(role, own, refresh); } catch (error) {
    // Some services do not say what they have. One of their models is known.
    if (known) return [[esc(error.message), [[known, '常用']]]];
    throw error;
  }
  const {models, can = {}} = answer, [needs, lacks] = ability[role];
  // A model without tools can still talk; one that is deaf or dumb is of no use.
  const about = name => !can[name] ? [unusable(name), !!unusable(name)] : can[name].includes(needs) ? ['', false] : [lacks, role !== 'chat'];
  const all = models.map(name => [name, ...about(name)]);
  const talks = name => !Object.values(madeFor).some(words => words.test(name));
  const fits = ([name, hint]) => !hint && (can[name] ? true : madeFor[role] ? madeFor[role].test(name) : talks(name));
  const first = all.filter(fits), rest = all.filter(entry => !fits(entry));
  const title = {chat: '对话', asr: '语音识别', tts: '语音合成'}[role];
  return first.length ? [[`${title}模型 ${first.length} 个`, first], [`其他模型 ${rest.length} 个`, rest]] : [['', all]];
};
/** The voices of the model that speaks, with what is known about them. */
async function voicesOf(d) {
  if (d.tts_provider !== 'local') return voices.find(([model]) => model.test(d.online_tts_model))?.[1] || [];
  const answer = await post('/api/ollama/voices', {base_url: d.ollama_url, model: d.local_tts_model});
  const about = name => (/chinese/.test(name) ? '中文' : '') + (/^female/.test(name) ? '女声' : /^male/.test(name) ? '男声' : '');
  const chinese = ([, hint]) => hint.startsWith('中文');
  return answer.voices.map(name => [name, about(name)]).sort((a, b) => chinese(b) - chinese(a));
}
lists.voices = async () => {
  const known = await voicesOf(services());
  if (!known.length) throw new Error('没有这个模型的音色列表，请按它的说明填写。');
  return [['', known]];
};
/** Take a voice that a model has as soon as the model is chosen. */
async function suitVoice() {
  const known = await voicesOf(services()).catch(() => []), d = services();
  if (known.length && !known.some(([name]) => name === d[voiceName(d)])) edit({[voiceName(d)]: known[0][0]});
}

// -------------------------------------------------------------------- page

/** Services being edited as the settings of the program. */
function settingsOf(d) {
  const change = {...d};
  change.online_audio = change.asr_provider === 'chat' && change.tts_provider === 'chat';
  // Unused services keep their fields, even if those are incomplete.
  for (const {prefix, field} of Object.values(roles)) {
    const own = change[field] === 'online', shared = change[field] === 'chat';
    if (!own) delete change[prefix + '_base_url'];
    if (!own && !shared) delete change[prefix + '_model'];
  }
  if (!['online', 'chat'].includes(change.tts_provider)) delete change.online_voice;
  return change;
}
const seconds = ms => (ms / 1000).toFixed(1) + ' 秒';
/** One question with everything that happened for it. */
function trace(turn) {
  const tokens = u => !u?.prompt_tokens ? '' : ` · 输入 ${u.prompt_tokens}` +
    (u.prompt_tokens_details?.cached_tokens ? `（缓存 ${u.prompt_tokens_details.cached_tokens}）` : '') + `，输出 ${u.completion_tokens}`;
  const call = c => `调用 <code>${esc(c.tool)} ${esc(JSON.stringify(c.arguments))}</code>`;
  const what = d => d.calls ? d.calls.map(call).join('，') : d.finish ? '没有别的事要做，结束'
    : d.began ? '尚未使用工具就开始回答，核实一次' : d.say ? `回答“${esc(d.say)}”` : '没有可用的内容';
  const step = s => {
    const e = s.effort, about = e && `${esc(e.model)}${e.json ? ' · JSON' : ''} · ${seconds(e.all)}${tokens(e.usage)}`;
    if (s.decision) return `${what(s.decision)}<br><small>${about}</small>`;
    if (s.ahead_ms > 20) return `等模型读完前面的对话<br><small>${seconds(s.ahead_ms)}</small>`;
    if (s.results) return s.results.map(r => `<code>${esc(r.length > 600 ? r.slice(0, 600) + '…' : r)}</code>`).join('<br>');
    return s.error ? `<span class="bad">${esc(s.error)}</span>` : '';
  };
  const total = turn.steps.find(s => s.all_ms)?.all_ms, steps = turn.steps.map(step).filter(Boolean);
  // Typed words need no recognition.
  if (turn.heard_ms > 20) steps.unshift(`语音识别<br><small>${seconds(turn.heard_ms)}</small>`);
  return `<details class="trace"><summary>${esc(turn.time)} ${esc(turn.words)}${total ? ` <small>${seconds(total)}</small>` : ''}</summary>
    <ol>${steps.map(s => `<li>${s}</li>`).join('')}</ol></details>`;
}

pages.ai = {
  title: 'AI 模型', subtitle: '对话、语音识别与语音合成',
  draw: () => layout('<section class="card" id="ai-services"></section>',
    card('系统提示词', '<div id="ai-prompt" class="flow"></div>', {name: 'MessageSquareText', hint: '定义助手的身份、语气与回答方式'}) +
    card('实时字幕', '<div id="ai-captions" class="settings"></div>', {name: 'AudioLines'}) +
    card('调试', '<div id="ai-debug" class="settings"></div><div id="ai-traces"></div>', {name: 'Activity'})),
  enter() {
    this.traces();
    if (!usualPrompt) get('/api/tools').then(({prompt}) => { usualPrompt = prompt; if (current === 'ai') drawPage(); }).catch(() => {});
  },
  leave() { draft = null; typedKeys = {}; ownAddress = {}; },
  /** The steps of the latest questions, if the user wants to see them. */
  async traces() {
    traces = state?.debug ? (await get('/api/debug').catch(() => null))?.turns : null;
    if (current === 'ai') drawPage();
  },
  update(all) {
    if (current !== 'ai') return;
    // A conversation has just ended.
    if (aiTalk && !state.talk && state.debug) this.traces();
    aiTalk = !!state.talk;
    put('#ai-debug', toggle('显示处理过程', state.debug, 'data-change="debug"', '最近 20 轮对话的步骤、用时与用量。仅保存在内存中，关闭后清除'));
    put('#ai-traces', !state.debug ? '' : (traces || []).map(trace).join('') || empty('暂无记录。提问后显示在这里。'));
    if (all || !draft) this.services();
    const {captions, system_prompt: prompt} = state.config;
    put('#ai-captions', setting('说话时显示文字', `<select data-change="captions" aria-label="实时字幕">
      ${options([['auto', '仅本机识别时'], ['on', '始终显示'], ['off', '关闭']], captions)}</select>`, '使用在线识别时会增加请求次数'));
    // An empty one stands for the usual one, which arrives a moment later.
    put('#ai-prompt', !prompt && !usualPrompt ? '' :
      `<textarea rows="9" data-change="prompt" maxlength="8000" aria-label="系统提示词">${esc(prompt || usualPrompt)}</textarea>` +
      (prompt ? `<div class="line"><span class="grow"></span>${button('恢复默认', 'prompt-reset')}</div>` : ''));
  },
  chat(d) {
    const kinds = [['online', '在线服务', 'OpenAI 兼容接口，需要 API 密钥'], ['local', '本机 Ollama', '离线运行，占用本机内存']];
    const fields = d.ai_provider === 'online' ? onlineFields(d, 'chat') : localFields(d, 'chat') + contextField();
    return '<p class="note">理解每一句话，决定回答、查询还是操作，并完成全部对话。</p>' + choices('chat', kinds, d.ai_provider) +
      `<div class="columns">${fields}</div>${formatField(d)}`;
  },
  asr(d) {
    const online = d.ai_provider === 'online', source = d.asr_provider;
    const hears = state.audio_chat_models.includes(d.online_model.trim()) || source === 'chat_model';
    const kinds = [
      ...(online ? [['chat', '与对话模型同一服务', '共用地址与密钥']] : []),
      ...(online && hears ? [['chat_model', '对话模型转写', '无需单独的识别模型，速度较慢']] : []),
      ['online', '其他在线服务', '单独配置地址与密钥'], ['local', '本机 Ollama', '录音不离开本机'],
    ];
    const fields = {
      online: () => onlineFields(d, 'asr'), chat: () => sharedFields(d, 'asr'), local: () => localFields(d, 'asr'),
      chat_model: () => '<p class="note">录音由对话模型转写，不需要其他设置。</p>',
    }[source];
    return choices('asr', kinds, source) + `<div class="columns">${fields()}</div>`;
  },
  tts(d) {
    const kinds = [
      ...(d.ai_provider === 'online' ? [['chat', '与对话模型同一服务', '共用地址与密钥']] : []),
      ['online', '其他在线服务', '单独配置地址与密钥'], ['local', '本机 Ollama', '离线合成'],
    ];
    const fields = {local: localFields, online: onlineFields, chat: sharedFields}[d.tts_provider];
    return choices('tts', kinds, d.tts_provider) + `<div class="columns">${fields(d, 'tts')}${voiceField(d)}</div>`;
  },
  services() {
    const d = services(), [model, how, ready] = aiSummary(), loaded = state.model_memory.models || [];
    const shares = role => role !== 'chat' && d[roles[role].field] === 'chat' && d.online_base_url && !providerOf(d.online_base_url)?.[role];
    const testable = (aiRole === 'chat' ? ['chat'] : ['asr', 'tts']).every(role => modelOf(d, role));
    const memory = loaded.length && state.config.ai_provider !== 'online' ? ` · 已载入 ${loaded.join('、')}` : '';
    const tabs = Object.entries(roles).map(([id, r]) => `<button type="button" role="tab" aria-selected="${id === aiRole}" data-act="ai-role"
      data-id="${id}">${r.title}<small>${esc(modelOf(d, id).replace(/:latest$/, '') || '未选择')}</small></button>`);
    const unsaved = draft || Object.values(typedKeys).some(Boolean);
    const html = `<header><span class="card-icon green">${icon('Bot')}</span>
        <div class="grow"><h2>模型服务</h2><p><span class="dot ${ready ? 'on' : ''}"></span> ${esc(model ? how + memory : '未选择对话模型')}</p></div>
        ${button(icon('Zap') + (aiRole === 'chat' ? '测试连接' : '测试语音'), 'ai-test', testable ? '' : 'disabled')}</header>
      <div class="roles" role="tablist">${tabs.join('')}</div><div class="flow">${this[aiRole](d)}</div>
      ${shares(aiRole) ? `<p class="note bad">无法确认该服务是否支持${roles[aiRole].title}。如不可用，请选择“其他在线服务”。</p>` : ''}
      <footer class="line ${draft ? 'changed' : ''}"><span class="grow">${draft ? '有未保存的修改' : ''}</span>
        ${draft ? button('放弃', 'ai-reset') : ''}<button class="primary" data-act="ai-save" ${unsaved ? '' : 'disabled'}>保存</button></footer>`;
    // Redraw while keeping the field somebody is in.
    const el = $('#ai-services'), field = document.activeElement, name = el.contains(field) && field.dataset.name;
    if (el.drawn === html) return;
    el.drawn = html; el.innerHTML = html;
    if (name) $(`[data-name="${name}"]`, el)?.focus();
  },
};
Object.assign(acts, {
  'ai-role': el => { aiRole = el.dataset.id; pages.ai.services(); },
  'ai-source': el => edit({[roles[el.dataset.role].field]: el.dataset.id}),
  'ai-provider'(el) {
    const {role} = el.dataset;
    ownAddress[role] = el.value === 'own';
    delete typedKeys[role];
    edit({[roles[role].prefix + '_base_url']: providers.find(p => p.id === el.value)?.url || ''});
  },
  // Remember every letter, so that nothing can be lost to a redraw.
  'ai-typed': el => { draft = {...services(), [el.dataset.name]: el.value.trim()}; $('[data-act=ai-save]').disabled = false; },
  'ai-field'(el) {
    edit({[el.dataset.name]: el.value.trim()});
    if (el.dataset.models === 'tts') return suitVoice();
  },
  'ai-key': el => { typedKeys[el.dataset.role] = el.value.trim(); $('[data-act=ai-save]').disabled = false; },
  'ai-reset': () => { draft = null; typedKeys = {}; ownAddress = {}; pages.ai.services(); },
  'ai-models': el => { const field = $('[data-list]', el.parentElement); field.focus(); return showList(field, true); },
  'ai-test': el => busy(el, async () => {
    const d = services();
    if (['asr', 'tts'].includes(aiRole)) {
      if (Object.values(typedKeys).some(Boolean)) return toast('请先保存密钥，再测试语音。', true);
      const r = await post('/api/online/voice', settingsOf(d));
      toast(`合成 ${seconds(r.voice_ms)}后开始出声；识别用了 ${seconds(r.words_ms)}，听到“${r.words}”`);
    } else {
      const r = await post('/api/online/test', {...settingsOf(d), api_key: typedKeys.chat || ''});
      toast(`${r.message}用时 ${seconds(r.latency_ms)}`, !r.ok);
    }
  }, '测试中…'),
  async 'ai-save'(el) {
    const change = settingsOf(services());
    for (const [role, {prefix, field}] of Object.entries(roles)) {
      if (change[field] === 'online' && typedKeys[role]) change[prefix + '_api_key'] = typedKeys[role];
    }
    await busy(el, async () => {
      Object.assign(state, await post('/api/config', change));
      draft = null; typedKeys = {}; ownAddress = {};
      toast('已保存');
    });
    pages.ai.services();
  },
  async debug(el) { await post('/api/debug', {on: el.checked}); state.debug = el.checked; return pages.ai.traces(); },
  captions: el => save({captions: el.value}),
  prompt: el => save({system_prompt: el.value}).then(() => {
    // Whoever empties the field gets the usual text again.
    $('#ai-prompt').drawn = null;
    drawPage();
  }),
  'prompt-reset': async () => {
    if (await ask('恢复默认的系统提示词？', '当前内容会被替换。', '恢复默认', true)) return save({system_prompt: ''}, '已恢复默认');
  },
});
