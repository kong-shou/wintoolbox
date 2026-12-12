//! BetterGI 日志片段解析。
//!
//! 只认五种行，其余全部忽略——日志里绝大部分是调试噪音：
//!
//! | 行 | 含义 |
//! |---|---|
//! | `交互或拾取："某物"` | 拾取/交互（**NPC 名字与对话选项也用这个前缀**，所以要做物品校验） |
//! | `→ 脚本执行结束: "路径", 耗时: N分N秒` | 一条脚本跑完，累加耗时 |
//! | `→ 脚本执行结束: "C1-2-..."` | 采集路线（路径形如 `字母+数字-数字-`） |
//! | `尝试钓取 "鱼名"` / `收杆成功` | 钓鱼尝试与成功 |
//! | `配置组 "名字" 加载完成` | 换配置组 |

use crate::taxonomy::Resolver;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub struct Segment {
    /// `HH:MM:SS ~ HH:MM:SS`；没有时间行时是 `? ~ ?`
    pub time_span: String,
    pub items: BTreeMap<String, u32>,
    /// exact / alias / fuzzy 三种命中各多少
    pub resolved_kind: BTreeMap<String, u32>,
    /// 看着像交互、但判定不是物品的文本（抽样给报告用）
    pub unresolved: BTreeMap<String, u32>,
    pub total_pickups: u32,
    pub routes: u32,
    pub fish_attempts: BTreeMap<String, u32>,
    pub fish_reel_ok: u32,
    pub script_minutes: f64,
    pub groups: BTreeMap<String, u32>,
}

impl Segment {
    pub fn is_empty_harvest(&self) -> bool {
        self.total_pickups == 0
            && self.routes == 0
            && self.fish_attempts.values().sum::<u32>() == 0
    }
}

/// 解析一段日志文本。
pub fn parse(text: &str, resolver: &Resolver) -> Segment {
    let mut seg = Segment::default();
    let mut first = None;
    let mut last = None;

    for line in text.lines() {
        if let Some(c) = re_time().captures(line) {
            let t = c.get(1).map(|m| m.as_str()).unwrap_or("");
            if first.is_none() {
                first = Some(t.to_string());
            }
            last = Some(t.to_string());
        }

        // 一行里可能有多条拾取（日志偶尔会拼在一行）
        for c in re_pickup().captures_iter(line) {
            let raw = c.get(1).map(|m| m.as_str()).unwrap_or("");
            match resolver.resolve(raw) {
                Some((name, hit)) => {
                    *seg.items.entry(name).or_insert(0) += 1;
                    *seg.resolved_kind.entry(hit.as_str().to_string()).or_insert(0) += 1;
                    seg.total_pickups += 1;
                }
                None => {
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() {
                        *seg.unresolved.entry(trimmed.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }

        if re_route().is_match(line) {
            seg.routes += 1;
        }

        if let Some(c) = re_script_end().captures(line) {
            let mins: f64 = c
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0.0);
            let secs: f64 = c
                .get(3)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0.0);
            seg.script_minutes += mins + secs / 60.0;
        }

        if let Some(c) = re_fish_attempt().captures(line) {
            let name = c.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            *seg.fish_attempts.entry(name).or_insert(0) += 1;
        }

        if re_reel_ok().is_match(line) {
            seg.fish_reel_ok += 1;
        }

        if let Some(c) = re_group_load().captures(line) {
            let name = c.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            *seg.groups.entry(name).or_insert(0) += 1;
        }
    }

    seg.time_span = format!(
        "{} ~ {}",
        first.unwrap_or_else(|| "?".into()),
        last.unwrap_or_else(|| "?".into())
    );
    // 报告里是 1 位小数；这里先取整到 0.1，避免浮点尾数进 JSON
    seg.script_minutes = (seg.script_minutes * 10.0).round() / 10.0;
    seg
}

fn re_time() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\[(\d{2}:\d{2}:\d{2})").expect("time 正则写错"))
}

fn re_pickup() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"交互或拾取："([^"]*)""#).expect("pickup 正则写错")
    })
}

fn re_script_end() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"→ 脚本执行结束: "([^"]*)", 耗时: (\d+)分([\d.]+)秒"#)
            .expect("script end 正则写错")
    })
}

fn re_route() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"→ 脚本执行结束: "[A-G]\d+-\d+-[^"]*", 耗时"#).expect("route 正则写错")
    })
}

fn re_fish_attempt() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"尝试钓取 "([^"]*)""#).expect("fish 正则写错"))
}

fn re_reel_ok() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("收杆成功").expect("reel 正则写错"))
}

fn re_group_load() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"配置组 "([^"]*)" 加载完成"#).expect("group 正则写错")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver() -> Resolver {
        Resolver::new(None)
    }

    /// 一段手工构造的日志，覆盖五种行与一个非物品交互。
    const SAMPLE: &str = r#"
[22:01:03.120] [INFO] 交互或拾取："墩墩桃"
[22:01:04.500] [INFO] 交互或拾取："对话"
[22:01:05.000] [INFO] 交互或拾取："珊瑚真珠"
[22:01:06.000] [INFO] 交互或拾取："某晶蝶"
[22:02:00.000] [INFO] 尝试钓取 "落日鳅鳅"
[22:02:05.000] [INFO] 收杆成功
[22:03:00.000] [INFO] → 脚本执行结束: "assets\ArtifactsPath\C1-2-测试路线\执行\x.json", 耗时: 2分30.0秒
[22:03:01.000] [INFO] → 脚本执行结束: "assets\ArtifactsPath\C1-2-测试路线\执行\y.json", 耗时: 0分0.000秒
[22:03:02.000] [INFO] → 脚本执行结束: "C1-2-采集路线", 耗时: 0分0.000秒
[22:04:00.000] [INFO] 配置组 "日常" 加载完成
"#;

    #[test]
    fn parses_sample_segment() {
        let seg = parse(SAMPLE, &resolver());
        assert_eq!(seg.total_pickups, 2, "墩墩桃 + 珊瑚真珠: {:?}", seg.items);
        assert_eq!(seg.items.get("墩墩桃"), Some(&1));
        assert_eq!(seg.items.get("珊瑚真珠"), Some(&1));
        // 「对话」是非物品；「某晶蝶」不在白名单 → 未识别
        assert_eq!(seg.unresolved.get("对话"), Some(&1));
        assert_eq!(seg.unresolved.get("某晶蝶"), Some(&1));
        assert_eq!(seg.fish_attempts.get("落日鳅鳅"), Some(&1));
        assert_eq!(seg.fish_reel_ok, 1);
        assert_eq!(seg.groups.get("日常"), Some(&1));
        assert_eq!(seg.time_span, "22:01:03 ~ 22:04:00");
        // 两条「脚本执行结束」都是 2分30 + 0分0
        assert!((seg.script_minutes - 2.5).abs() < 0.01, "{}", seg.script_minutes);
    }

    #[test]
    fn route_regex_matches_only_route_paths() {
        assert!(re_route().is_match(r#"→ 脚本执行结束: "C1-2-采集路线", 耗时: 0分1.0秒"#));
        assert!(!re_route().is_match(
            r#"→ 脚本执行结束: "assets\ArtifactsPath\普通98点1号线", 耗时: 0分1.0秒"#
        ));
    }

    #[test]
    fn empty_text_is_empty_segment() {
        let seg = parse("", &resolver());
        assert_eq!(seg.total_pickups, 0);
        assert_eq!(seg.time_span, "? ~ ?");
        assert!(seg.is_empty_harvest());
    }
}
