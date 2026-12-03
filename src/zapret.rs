//! Strategy .bat parsing and winws helpers (mirrors what service.bat does).

use std::fs;
use std::path::Path;

use crate::{paths, sys};

// ---------------------------------------------------------------- game filter

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameMode {
    Off,
    All,
    Tcp,
    Udp,
}

impl GameMode {
    pub const ALL: [GameMode; 4] = [GameMode::Off, GameMode::All, GameMode::Tcp, GameMode::Udp];

    pub fn label(self) -> &'static str {
        match self {
            GameMode::Off => "выключен",
            GameMode::All => "TCP и UDP",
            GameMode::Tcp => "только TCP",
            GameMode::Udp => "только UDP",
        }
    }

    pub fn read() -> Self {
        GameFilter::read().mode
    }

    pub fn write(self) -> std::io::Result<()> {
        let path = paths::game_flag();
        let existing = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if let Some(text) = existing.as_deref().filter(|text| text.contains('=')) {
            let filter = GameFilter::parse(text);
            return fs::write(path, format!("mode={}\r\ntcp={}\r\nudp={}\r\n", self.key(), filter.tcp, filter.udp));
        }
        if self == Self::Off {
            return if existing.is_some() { fs::remove_file(path) } else { Ok(()) };
        }
        fs::create_dir_all(paths::utils())?;
        fs::write(path, format!("{}\r\n", self.key()))
    }

    fn key(self) -> &'static str {
        match self {
            Self::Off => "disabled",
            Self::All => "all",
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }

    fn parse(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "all" => Self::All,
            "tcp" => Self::Tcp,
            "udp" => Self::Udp,
            _ => Self::Off,
        }
    }
}

struct GameFilter {
    mode: GameMode,
    tcp: String,
    udp: String,
}

impl GameFilter {
    fn defaults(mode: GameMode) -> Self {
        Self {
            mode,
            tcp: "1024-65535".into(),
            udp: "1024-65535".into(),
        }
    }

    fn read() -> Self {
        match fs::read_to_string(paths::game_flag()) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::defaults(GameMode::Off),
        }
    }

    fn parse(text: &str) -> Self {
        let text = text.trim_start_matches('\u{feff}');
        if !text.contains('=') {
            let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            let mode = match GameMode::parse(first) {
                GameMode::Off => GameMode::Udp, // Legacy presence flag, including an empty file.
                mode => mode,
            };
            return Self::defaults(mode);
        }
        let mut filter = Self::defaults(GameMode::Off);
        for line in text.lines().map(str::trim) {
            match line.split_once('=') {
                Some((key, value)) => match key.trim().to_ascii_lowercase().as_str() {
                    "mode" => filter.mode = GameMode::parse(value.trim()),
                    "tcp" => filter.tcp = Self::port_range(value),
                    "udp" => filter.udp = Self::port_range(value),
                    _ => {}
                },
                None => {
                    let mode = GameMode::parse(line);
                    if mode != GameMode::Off {
                        filter.mode = mode;
                    }
                }
            }
        }
        filter
    }

    fn port_range(value: &str) -> String {
        fn port(s: &str) -> Option<u16> {
            if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse().ok()
        }

        let value = value.replace(' ', "");
        if value.split(',').all(|item| {
            let (first, last) = item.split_once('-').unwrap_or((item, item));
            matches!((port(first), port(last)), (Some(first), Some(last)) if first <= last)
        }) {
            value
        } else {
            "1024-65535".into()
        }
    }

    fn expand(&self, args: &str) -> String {
        let (tcp, udp, legacy) = match self.mode {
            GameMode::Off => ("12", "12", "12"),
            GameMode::All => (self.tcp.as_str(), self.udp.as_str(), self.tcp.as_str()),
            GameMode::Tcp => (self.tcp.as_str(), "12", self.tcp.as_str()),
            GameMode::Udp => ("12", self.udp.as_str(), self.udp.as_str()),
        };
        let args = replace_ci(args, "%GameFilterTCP%", tcp);
        let args = replace_ci(&args, "%GameFilterUDP%", udp);
        replace_ci(&args, "%GameFilter%", legacy)
    }
}

#[cfg(test)]
mod game_filter_tests {
    use super::{add_call_of_duty_hosts, GameFilter};

    const PLACEHOLDERS: &str = "%GameFilterTCP% %GameFilterUDP% %GameFilter%";

    #[test]
    fn legacy_game_filter_modes_still_expand() {
        for (flag, expanded) in [
            ("", "12 1024-65535 1024-65535"),
            ("udp\r\n", "12 1024-65535 1024-65535"),
            ("tcp", "1024-65535 12 1024-65535"),
            ("all", "1024-65535 1024-65535 1024-65535"),
        ] {
            assert_eq!(GameFilter::parse(flag).expand(PLACEHOLDERS), expanded);
        }
    }

    #[test]
    fn service_bat_ranges_expand_for_each_mode() {
        for (mode, expanded) in [
            ("disabled", "12 12 12"),
            ("all", "3074,27015 3074,27031-27036 3074,27015"),
            ("tcp", "3074,27015 12 3074,27015"),
            ("udp", "12 3074,27031-27036 3074,27031-27036"),
        ] {
            let flag = format!("mode={mode}\r\ntcp=3074, 27015\r\nudp=3074,27031-27036\r\n");
            assert_eq!(GameFilter::parse(&flag).expand(PLACEHOLDERS), expanded);
        }
    }

    #[test]
    fn invalid_ranges_fall_back_independently() {
        let filter = GameFilter::parse("mode=all\ntcp=3074,27036-27031\nudp=3074");
        assert_eq!(filter.expand(PLACEHOLDERS), "1024-65535 3074 1024-65535");
    }

    #[test]
    fn call_of_duty_domains_extend_only_general_hostlist_rules() {
        let base = r#"--filter-udp=443 --hostlist="%LISTS%list-general.txt" --new --filter-l7=discord --new --filter-tcp=443 --hostlist="%LISTS%list-general.txt""#;
        let args = add_call_of_duty_hosts(base).unwrap();
        assert_eq!(args.matches("--hostlist-domains=callofduty.com,demonware.net,s.activision.com").count(), 2);
        assert!(args.contains("--new --filter-l7=discord --new"));
        assert!(add_call_of_duty_hosts("--filter-l7=discord").is_err());
    }

    #[test]
    #[ignore = "uses the installed Flowseal strategy"]
    fn installed_general_alt_supports_call_of_duty_preset() {
        let root = std::path::PathBuf::from(std::env::var_os("ZAPRET_COD_TEST_ROOT").unwrap());
        crate::paths::set_root(root.clone(), root.clone());
        let bat = root.join("general (ALT).bat");
        let normal = super::build_command(&bat, false).unwrap().args;
        let cod = super::build_command(&bat, true).unwrap().args;
        assert!(!normal.contains("--hostlist-domains=callofduty.com"));
        assert!(cod.contains("--hostlist-domains=callofduty.com,demonware.net,s.activision.com"));
        assert!(cod.contains("--filter-l7=discord,stun"));
        assert!(cod.contains("--filter-udp=12 "));
    }
}


// ----------------------------------------------------------------- bat parser

fn replace_ci(s: &str, from: &str, to: &str) -> String {
    // ASCII lowercasing keeps byte offsets identical, so indices map back to `s`.
    let ls = s.to_ascii_lowercase();
    let lf = from.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(pos) = ls[i..].find(&lf) {
        out.push_str(&s[i..i + pos]);
        out.push_str(to);
        i += pos + lf.len();
    }
    out.push_str(&s[i..]);
    out
}

fn leftover_var(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let mut j = i + 1;
            if j < b.len() && (b[j].is_ascii_alphabetic() || b[j] == b'_') {
                j += 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
                if j < b.len() && b[j] == b'%' {
                    let variable = &s[i..=j];
                    if !["%BIN%", "%LISTS%", "%LUA%"].iter().any(|known| variable.eq_ignore_ascii_case(known)) {
                        return Some(variable.to_string());
                    }
                    i = j;
                }
            }
        }
        i += 1;
    }
    None
}

pub const CALL_OF_DUTY: &str = "Call of Duty";
pub const CALL_OF_DUTY_HOSTLIST: &str = include_str!("../lists/list-call-of-duty.txt");
const GENERAL_HOSTLIST_ARG: &str = r#"--hostlist="%LISTS%list-general.txt""#;

pub fn call_of_duty_base(strategies: &[String]) -> Option<&str> {
    ["general (ALT).bat", "general.bat"]
        .iter()
        .find_map(|base| strategies.iter().find(|name| name.eq_ignore_ascii_case(base)).map(String::as_str))
}

pub struct StrategyCommand {
    pub exe: &'static str,
    pub args: String,
}

fn batch_token(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    if let Some(quoted) = line.strip_prefix('"') {
        return quoted.split_once('"').unwrap_or((quoted, ""));
    }
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    line.split_at(end)
}

fn strategy_line(line: &str) -> Option<(&'static str, &str)> {
    let line = line.trim_start().trim_start_matches('@');
    let (mut token, mut rest) = batch_token(line);
    if token.eq_ignore_ascii_case("start") {
        if rest.trim_start().starts_with('"') {
            // CMD interprets a leading quoted token after START as a window title.
            (_, rest) = batch_token(rest);
        }
        (token, rest) = batch_token(rest);
        while token.starts_with('/') {
            (token, rest) = batch_token(rest);
        }
    }
    let name = token.rsplit(['\\', '/', '%']).next()?;
    let exe = paths::WINWS_NAMES.into_iter().find(|exe| name.eq_ignore_ascii_case(exe))?;
    Some((exe, rest.trim_start()))
}

fn unescape_batch_args(args: &str) -> String {
    let mut unescaped = String::with_capacity(args.len());
    let mut quoted = false;
    let mut chars = args.chars();
    while let Some(c) = chars.next() {
        match c {
            '^' if !quoted => unescaped.push(chars.next().unwrap_or(c)),
            '"' => {
                quoted = !quoted;
                unescaped.push(c);
            }
            _ => unescaped.push(c),
        }
    }
    unescaped
}

/// Read the executable and arguments without running the strategy's batch file.
pub fn build_command(bat: &Path, call_of_duty: bool) -> Result<StrategyCommand, String> {
    let bytes = fs::read(bat).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let filter = if call_of_duty { GameFilter::defaults(GameMode::Off) } else { GameFilter::read() };
    let ws_mode = match fs::read_to_string(paths::youtube_ws_flag()) {
        Ok(text) => text.trim_start_matches('\u{feff}').lines()
            .filter_map(|line| line.trim().split_once('='))
            .filter(|(key, _)| key.eq_ignore_ascii_case("mode"))
            .map(|(_, mode)| mode.to_ascii_lowercase())
            .last()
            .unwrap_or_default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "ws-disorder".into(),
        Err(_) => String::new(),
    };
    parse_command(&text, paths::root(), &filter, &ws_mode, call_of_duty)
}

fn parse_command(text: &str, root: &Path, filter: &GameFilter, ws_mode: &str, call_of_duty: bool) -> Result<StrategyCommand, String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let (exe, mut line) = lines.find_map(strategy_line)
        .ok_or("В стратегии не найдена команда запуска winws.exe или winws2.exe.")?;

    let mut args = String::new();
    loop {
        let line_text = line.trim();
        if let Some(part) = line_text.strip_suffix('^') {
            args.push_str(part.trim_end());
            args.push(' ');
            let Some(next) = lines.find(|line| !line.trim().is_empty()) else { break };
            line = next;
        } else {
            args.push_str(line_text);
            break;
        }
    }
    if args.trim().is_empty() {
        return Err(format!("Аргументы {exe} пусты."));
    }
    args = unescape_batch_args(&args);

    if call_of_duty {
        args = add_call_of_duty_hosts(&args)?;
    }
    args = expand_youtube_ws(&args, ws_mode);
    args = filter.expand(&args);
    if let Some(v) = leftover_var(&args) {
        return Err(format!("В стратегии осталась нераспознанная переменная {v}."));
    }
    for (variable, dir) in [("%BIN%", "bin"), ("%LISTS%", "lists"), ("%LUA%", "lua")] {
        args = replace_ci(&args, variable, &format!("{}\\", paths::win(&root.join(dir))));
    }
    args = replace_ci(&args, "%~dp0", &format!("{}\\", paths::win(root)));
    Ok(StrategyCommand { exe, args: args.trim().to_string() })
}

fn expand_youtube_ws(args: &str, mode: &str) -> String {
    // Keep these options in sync with Flowseal's service.bat (youtube_ws_status).
    let (actions, extra) = match mode {
        "ws-fake" => ("--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero", " --blob=gz:0x00000000"),
        "ws-disorder" => ("--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero", ""),
        "ws-disorder2" => ("--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero", ""),
        _ => ("", ""),
    };
    let (options, profile) = if actions.is_empty() {
        (String::new(), String::new())
    } else {
        let options = format!(r#"--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@"%LUA%wssize-compensate.lua" --lua-init=@"%LUA%wssize-retry.lua"{extra}"#);
        let profile = format!("--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --in-range=-s1 --lua-desync=wssize_first_retry --lua-desync=wssize_compensate --in-range=x --lua-desync=wssize:wsize=1:scale=1 --payload=tls_client_hello {actions} --new");
        (options, profile)
    };
    let args = replace_ci(args, "%YoutubeWSOptions%", &options);
    replace_ci(&args, "%YoutubeWSProfile%", &profile)
}

#[cfg(test)]
mod strategy_tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    #[test]
    fn selects_engine_from_start_command_and_expands_zapret2_paths() {
        let text = concat!(
            "rem Old command: winws.exe\r\n",
            "@start \"winws.exe\" /min \"%BIN%WINWS2.EXE\" --filter-tcp=%GameFilterTCP% %YoutubeWSOptions% ^\r\n",
            "\r\n",
            "  %YoutubeWSProfile% ^\r\n",
            " --lua-init=@\"%LUA%blobs.lua\" --hostlist=\"%LISTS%user  list.txt\"\r\n",
        );
        let root = Path::new(r"C:\Zapret  Test");
        let filter = GameFilter::parse("mode=tcp\ntcp=12345");
        let launch = parse_command(text, root, &filter, "ws-fake", false).unwrap();
        assert_eq!(launch.exe, "winws2.exe");
        assert!(launch.args.contains("--filter-tcp=12345"));
        assert!(launch.args.contains("--blob=gz:0x00000000"));
        assert!(launch.args.contains("--name=GooglevideoWS"));
        assert!(launch.args.contains(r#"--lua-init=@"C:\Zapret  Test\lua\blobs.lua""#));
        assert!(launch.args.contains(r#"--hostlist="C:\Zapret  Test\lists\user  list.txt""#));
        assert!(!launch.args.contains('%'));

        let disabled = parse_command(text, root, &filter, "disabled", false).unwrap();
        assert!(!disabled.args.contains("GooglevideoWS"));
        assert!(!disabled.args.contains("wssize-retry.lua"));
    }

    #[test]
    fn preserves_legacy_arguments_and_reports_unknown_variables() {
        let filter = GameFilter::defaults(GameMode::Off);
        let root = Path::new(r"C:\Zapret");
        let text = r#"start "zapret" /min "%BIN%winws.exe" --wf-tcp=80,443,%GameFilter% --dpi-desync-fake-tls=^! --hostlist="%LISTS%user^!.txt""#;
        let launch = parse_command(text, root, &filter, "ws-disorder", false).unwrap();
        assert_eq!(launch.exe, "winws.exe");
        assert_eq!(launch.args, r#"--wf-tcp=80,443,12 --dpi-desync-fake-tls=! --hostlist="C:\Zapret\lists\user^!.txt""#);
        let bad = format!("{text} --hostlist=\"%LISTS%file.txt\" %UNKNOWN%");
        assert!(parse_command(&bad, root, &filter, "", false).err().unwrap().contains("%UNKNOWN%"));
    }

    #[test]
    #[ignore = "requires extracted Flowseal releases on disk"]
    fn installed_strategies_pass_engine_dry_run() {
        let roots = std::env::var_os("ZAPRET_STRATEGY_TEST_ROOTS").unwrap();
        let filter = GameFilter::defaults(GameMode::Off);
        for root in std::env::split_paths(&roots) {
            let mut checked = 0;
            for entry in fs::read_dir(&root).unwrap().flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !name.starts_with("general") || !name.ends_with(".bat") {
                    continue;
                }
                let text = fs::read_to_string(entry.path()).unwrap();
                for mode in ["disabled", "ws-disorder", "ws-disorder2", "ws-fake"] {
                    let launch = parse_command(&text, &root, &filter, mode, name == "general (alt).bat").unwrap();
                    let bin = root.join("bin");
                    let output = std::process::Command::new(bin.join(launch.exe))
                        .current_dir(&bin)
                        .env("__COMPAT_LAYER", "RunAsInvoker")
                        .arg("--dry-run")
                        .raw_arg(&launch.args)
                        .output()
                        .unwrap();
                    assert!(
                        output.status.success(),
                        "{} {name} ({mode}): {}\n{}",
                        root.display(),
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                    checked += 1;
                }
            }
            assert!(checked > 0, "no strategies in {}", root.display());
            println!("{}: {checked} dry-runs", root.display());
        }
    }
}

fn add_call_of_duty_hosts(args: &str) -> Result<String, String> {
    if !args.to_ascii_lowercase().contains(&GENERAL_HOSTLIST_ARG.to_ascii_lowercase()) {
        return Err("В базовой стратегии нет списка list-general.txt для подключения доменов Call of Duty.".into());
    }
    let domains = CALL_OF_DUTY_HOSTLIST.lines().map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>().join(",");
    let argument = format!("{GENERAL_HOSTLIST_ARG} --hostlist-domains={domains}");
    Ok(replace_ci(args, GENERAL_HOSTLIST_ARG, &argument))
}

// ------------------------------------------------------------------ strategies

fn natural_key(s: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push_str(&format!("{digits:0>8}"));
                digits.clear();
            }
            out.extend(c.to_lowercase());
        }
    }
    if !digits.is_empty() {
        out.push_str(&format!("{digits:0>8}"));
    }
    out
}

pub fn list_strategies() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(paths::root())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| {
                    let l = n.to_ascii_lowercase();
                    l.ends_with(".bat") && !l.starts_with("service")
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|a| natural_key(a));
    v
}

pub fn strip_bat(s: &str) -> &str {
    if s.to_ascii_lowercase().ends_with(".bat") {
        &s[..s.len() - 4]
    } else {
        s
    }
}

pub fn ensure_user_lists() {
    let l = paths::lists();
    let _ = fs::create_dir_all(&l);
    let defaults = [
        ("ipset-exclude-user.txt", "203.0.113.113/32\r\n"),
        ("list-general-user.txt", "# Never leave this file empty\r\ndomain.example.abc\r\n"),
        ("list-exclude-user.txt", "domain.example.abc\r\n"),
    ];
    for (name, body) in defaults {
        let f = l.join(name);
        if !f.exists() {
            let _ = fs::write(f, body);
        }
    }
}

pub fn enable_tcp_timestamps() {
    sys::run(&sys::system32("netsh.exe"), "interface tcp set global timestamps=enabled");
}

pub fn tcp_timestamps_enabled() -> bool {
    let (_, out) = sys::run(&sys::system32("netsh.exe"), "interface tcp show global");
    out.lines().any(|l| {
        let l = l.to_lowercase();
        (l.contains("timestamps") || l.contains("метки")) && (l.contains("enabled") || l.contains("включ"))
    })
}

pub fn local_version() -> String {
    if let Ok(v) = fs::read_to_string(paths::version_txt()) {
        let v = v.trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    if let Ok(b) = fs::read(paths::service_bat()) {
        let t = String::from_utf8_lossy(&b);
        let l = t.to_ascii_lowercase();
        if let Some(i) = l.find("set \"local_version=") {
            let rest = &t[i + "set \"local_version=".len()..];
            if let Some(end) = rest.find('"') {
                return rest[..end].trim().to_string();
            }
        }
    }
    "?".into()
}
