//! The program inside a container, as the image for Docker starts it.
//!
//! There is no service manager to start it again and no package to replace,
//! and it may stand in a network of its own, in which no screen can be found.

use std::fs;
use std::path::Path;
use std::sync::LazyLock;

/// Where the image keeps the settings, and where it expects music.
pub const DATA: &str = "/data";
pub const MUSIC: &str = "/music";

/// What to do about a network of its own.
pub const ADVICE: &str = "容器没有使用主机网络，找不到局域网中的屏幕，屏幕也连不上它。\
                          请把网络模式改为 host（network_mode: host），再重新创建容器。";

/// Whether this is a container. `packaging/docker/Dockerfile` says so.
pub fn is_here() -> bool {
    static HERE: LazyLock<bool> = LazyLock::new(|| std::env::var_os("INKSTAND_CONTAINER").is_some());
    *HERE
}

/// Whether the container stands behind the computer instead of using its
/// network. Nothing that it tells everybody leaves the computer then, and the
/// address it knows means nothing to a screen.
pub fn is_cut_off() -> bool {
    let routes = || fs::read_to_string("/proc/net/route").unwrap_or_default();
    is_here() && cut_off(Path::new("/sys/class/net"), &routes())
}

fn cut_off(net: &Path, routes: &str) -> bool {
    let columns = |line: &str| line.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let way_out = routes.lines().skip(1).map(columns).find(|way| way.get(1).is_some_and(|to| to == "00000000"));
    let Some(way_out) = way_out else { return false };
    // What containers are connected with is only seen from outside of them.
    let outside = |name: &str| ["docker", "br-", "veth", "podman", "cni"].iter().any(|start| name.starts_with(start));
    let mut names = fs::read_dir(net).into_iter().flatten().flatten().map(|e| e.file_name());
    if names.any(|name| outside(&name.to_string_lossy())) {
        return false;
    }
    let read = |file: &str| fs::read_to_string(net.join(&way_out[0]).join(file)).unwrap_or_default();
    // One end of a pair, whose other end has another number. Some networks
    // give a container an address of the home network; they name their kind.
    let kind = read("uevent").lines().find_map(|line| line.strip_prefix("DEVTYPE=").map(str::to_string));
    kind.is_none_or(|kind| kind == "veth") && read("ifindex").trim() != read("iflink").trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTES: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
                          eth0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\n\
                          eth0\t00000000\t010011AC\t0003\t0\t0\t0\t00000000\n";

    /// Interfaces with their number, that of the other end, and their kind.
    fn net(interfaces: &[(&str, &str, &str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, own, other, kind) in interfaces {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("ifindex"), format!("{own}\n")).unwrap();
            fs::write(folder.join("iflink"), format!("{other}\n")).unwrap();
            let kind = if kind.is_empty() { String::new() } else { format!("DEVTYPE={kind}\n") };
            fs::write(folder.join("uevent"), format!("{kind}INTERFACE={name}\nIFINDEX={own}\n")).unwrap();
        }
        dir
    }

    #[test]
    fn a_network_of_its_own_is_noticed() {
        let lo = ("lo", "1", "1", "");
        let cases = [
            ("a network of Docker", vec![lo, ("eth0", "42", "43", "")], true),
            ("the same on newer systems", vec![lo, ("eth0", "42", "43", "veth")], true),
            ("that of the computer", vec![lo, ("eth0", "2", "2", ""), ("docker0", "3", "3", "bridge")], false),
            (
                "a computer that is a container",
                vec![lo, ("eth0", "2", "9", ""), ("docker0", "3", "3", "bridge")],
                false,
            ),
            ("an address in the home network", vec![lo, ("eth0", "5", "2", "macvlan")], false),
            ("a computer without other containers", vec![lo, ("eth0", "2", "2", "")], false),
        ];
        for (what, interfaces, expected) in cases {
            assert_eq!(cut_off(net(&interfaces).path(), ROUTES), expected, "{what}");
        }
        let alone = net(&[lo]);
        assert!(!cut_off(alone.path(), "Iface\tDestination\n"), "no network at all");
        assert!(!is_here() && !is_cut_off());
    }
}
