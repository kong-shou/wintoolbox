//! 物品分类与名称纠错。
//!
//! # 数据是资产，不是代码
//!
//! 两份 JSON 都由旧 Python 脚本导出，**不要在 Rust 里手写物品名单**：
//! - `assets/taxonomy.json`：分类集合、背包页签顺序、OCR 别名（源自 `item_taxonomy.py`）
//! - `assets/item_types.json`：632 项物品的（页签, 类型）（源自 `item_types.json`）
//!
//! 以后游戏更新物品，重跑导出脚本换这两个文件即可，Rust 侧不用动。
//!
//! # 两道判定
//!
//! 1. [`Resolver::resolve`]：把日志里 OCR 出来的文本变成"标准物品名"，
//!    或者判定它根本不是物品（NPC 名字、对话选项与拾取共用同一条日志前缀）。
//! 2. [`Taxonomy::classify`]：把标准物品名归到「背包页签 + 物品类型」。

use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

const TAXONOMY_JSON: &str = include_str!("../assets/taxonomy.json");
const ITEM_TYPES_JSON: &str = include_str!("../assets/item_types.json");

/// BetterGI 安装目录下的拾取白名单（631 项）。有就用，没有退回内置词表。
const WHITELIST_REL: &str = r"Assets\Config\Pick\default_pick_white_lists.json";

#[derive(Debug, Deserialize)]
struct RawTaxonomy {
    #[serde(rename = "tabOrder")]
    tab_order: Vec<String>,
    #[serde(rename = "materialOrder")]
    material_order: Vec<String>,
    alias: HashMap<String, String>,
    sets: RawSets,
}

#[derive(Debug, Deserialize)]
struct RawSets {
    specialty: Vec<String>,
    food: Vec<String>,
    #[serde(rename = "monsterDrop")]
    monster_drop: Vec<String>,
    ore: Vec<String>,
    fish: Vec<String>,
    gather: Vec<String>,
    #[serde(rename = "charMat")]
    char_mat: Vec<String>,
    #[serde(rename = "expBook")]
    exp_book: Vec<String>,
    #[serde(rename = "forgeOre")]
    forge_ore: Vec<String>,
    #[serde(rename = "weaponBlueprint")]
    weapon_blueprint: Vec<String>,
    weapon: Vec<String>,
    artifact: Vec<String>,
    quest: Vec<String>,
    chest: Vec<String>,
    #[serde(rename = "nonItem")]
    non_item: Vec<String>,
    #[serde(rename = "artifactSets")]
    artifact_sets: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawItemTypes {
    items: HashMap<String, Vec<String>>,
}

/// 纠错命中方式。写进报告，便于判断白名单/别名是否需要维护。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Exact,
    Alias,
    Fuzzy,
}

impl Hit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Alias => "alias",
            Self::Fuzzy => "fuzzy",
        }
    }
}

pub struct Taxonomy {
    pub tab_order: Vec<String>,
    pub material_order: Vec<String>,
    alias: HashMap<String, String>,

    specialty: HashSet<String>,
    food: HashSet<String>,
    monster_drop: HashSet<String>,
    ore: HashSet<String>,
    fish: HashSet<String>,
    gather: HashSet<String>,
    char_mat: HashSet<String>,
    exp_book: HashSet<String>,
    forge_ore: HashSet<String>,
    weapon_blueprint: HashSet<String>,
    weapon: HashSet<String>,
    artifact: HashSet<String>,
    quest: HashSet<String>,
    chest: HashSet<String>,
    non_item: HashSet<String>,
    artifact_sets: Vec<String>,

    item_types: HashMap<String, (String, String)>,
}

static TAXONOMY: OnceLock<Taxonomy> = OnceLock::new();

impl Taxonomy {
    pub fn get() -> &'static Taxonomy {
        TAXONOMY.get_or_init(|| {
            let raw: RawTaxonomy = serde_json::from_str(TAXONOMY_JSON)
                .expect("assets/taxonomy.json 解析失败（文件被改坏了？）");
            let types: RawItemTypes = serde_json::from_str(ITEM_TYPES_JSON)
                .expect("assets/item_types.json 解析失败（文件被改坏了？）");
            let s = raw.sets;
            let set = |v: Vec<String>| v.into_iter().collect::<HashSet<_>>();
            Self {
                tab_order: raw.tab_order,
                material_order: raw.material_order,
                alias: raw.alias,
                specialty: set(s.specialty),
                food: set(s.food),
                monster_drop: set(s.monster_drop),
                ore: set(s.ore),
                fish: set(s.fish),
                gather: set(s.gather),
                char_mat: set(s.char_mat),
                exp_book: set(s.exp_book),
                forge_ore: set(s.forge_ore),
                weapon_blueprint: set(s.weapon_blueprint),
                weapon: set(s.weapon),
                artifact: set(s.artifact),
                quest: set(s.quest),
                chest: set(s.chest),
                non_item: set(s.non_item),
                artifact_sets: s.artifact_sets,
                item_types: types
                    .items
                    .into_iter()
                    .filter_map(|(k, v)| {
                        // 期望 [页签, 类型]；格式不对就跳过这一项，不让整表失效
                        if v.len() >= 2 {
                            Some((k, (v[0].clone(), v[1].clone())))
                        } else {
                            None
                        }
                    })
                    .collect(),
            }
        })
    }

    /// 内置词表（白名单缺失时的兜底）。
    pub fn known_items(&self) -> impl Iterator<Item = &String> {
        self.specialty
            .iter()
            .chain(&self.food)
            .chain(&self.monster_drop)
            .chain(&self.ore)
            .chain(&self.fish)
            .chain(&self.gather)
            .chain(&self.char_mat)
            .chain(&self.exp_book)
            .chain(&self.forge_ore)
            .chain(&self.weapon_blueprint)
            .chain(&self.weapon)
            .chain(&self.artifact)
            .chain(&self.quest)
            .chain(&self.chest)
    }

    pub fn is_non_item(&self, s: &str) -> bool {
        self.non_item.contains(s)
    }

    pub fn alias_of(&self, s: &str) -> Option<&str> {
        self.alias.get(s).map(String::as_str)
    }

    pub fn artifact_sets(&self) -> &[String] {
        &self.artifact_sets
    }

    /// 标准物品名 → (页签, 类型)。未收录的归「材料 · 其他」。
    pub fn classify(&self, name: &str) -> (String, String) {
        if let Some((tab, typ)) = self.item_types.get(name) {
            return (tab.clone(), typ.clone());
        }

        let tab = |t: &str| (t.to_string(), t.to_string());
        let mat = |t: &str| ("材料".to_string(), t.to_string());

        if self.weapon.contains(name) {
            return tab("武器");
        }
        if self.artifact.contains(name) {
            return tab("圣遗物");
        }
        if self.exp_book.contains(name) {
            return ("养成道具".into(), "角色经验".into());
        }
        if self.forge_ore.contains(name) {
            return ("养成道具".into(), "武器强化素材".into());
        }
        if self.weapon_blueprint.contains(name) {
            return ("养成道具".into(), "武器培养素材".into());
        }
        if self.char_mat.contains(name) || re_gem().is_match(name) {
            return ("养成道具".into(), "角色培养素材".into());
        }
        if re_talent().is_match(name) {
            return ("养成道具".into(), "天赋培养素材".into());
        }
        if re_train().is_match(name) {
            return ("养成道具".into(), "角色经验".into());
        }
        if self.chest.contains(name) {
            return tab("宝箱");
        }
        if self.quest.contains(name) {
            return tab("任务道具");
        }
        if self.specialty.contains(name) {
            return mat("地方特产");
        }
        if self.food.contains(name) {
            return mat("食材与炼金");
        }
        if self.monster_drop.contains(name) {
            return mat("怪物掉落");
        }
        if self.ore.contains(name) {
            return mat("矿物");
        }
        if self.fish.contains(name) {
            return mat("鱼类");
        }
        if self.gather.contains(name) {
            return mat("采集物");
        }
        if re_seed().is_match(name) {
            return mat("种子");
        }

        // 规则兜底：日志里常出现被截断的套装名（「冒险家」「游医」）
        if self.artifact_sets.iter().any(|s| s == name) {
            return tab("圣遗物");
        }
        if self.artifact_sets.iter().any(|s| name.contains(s.as_str()))
            && re_artifact_tail().is_match(name)
        {
            return tab("圣遗物");
        }
        if re_weapon_tail().is_match(name) {
            return tab("武器");
        }
        if re_loot_tail().is_match(name) {
            return mat("怪物掉落");
        }
        if name.contains('矿') && !name.ends_with("矿工") {
            return mat("矿物");
        }
        if name.ends_with('鱼') || name.ends_with('鳅') {
            return mat("鱼类");
        }
        mat("其他")
    }

    fn order_key(&self, key: &(String, String)) -> (usize, usize) {
        let tab = self
            .tab_order
            .iter()
            .position(|t| t == &key.0)
            .unwrap_or(99);
        let typ = self
            .material_order
            .iter()
            .position(|t| t == &key.1)
            .unwrap_or(99);
        (tab, typ)
    }

    /// 按背包页签顺序 + 材料类型顺序排序（报告输出用）。
    pub fn sort_keys(&self, keys: &mut [(String, String)]) {
        keys.sort_by_key(|k| self.order_key(k));
    }
}

/// 一次统计用的名称解析器：白名单 + 纠错缓存。
///
/// 白名单随 BetterGI 版本变，所以每次动作现场构造；不在插件里做全局缓存。
pub struct Resolver {
    whitelist: Vec<String>,
    universe: HashSet<String>,
    cache: RefCell<HashMap<String, Option<(String, Hit)>>>,
}

impl Resolver {
    /// `log_dir` 用来向上找 `Assets\Config\Pick\default_pick_white_lists.json`；
    /// 找不到就只用内置词表（仍能工作，只是少了官方白名单里的新物品）。
    pub fn new(log_dir: Option<&Path>) -> Self {
        let tax = Taxonomy::get();
        let mut whitelist: Vec<String> = Vec::new();

        if let Some(dir) = log_dir {
            if let Some(root) = dir.parent() {
                let path = root.join(WHITELIST_REL);
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Ok(list) = serde_json::from_slice::<Vec<String>>(&bytes) {
                        whitelist = list
                            .into_iter()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                }
            }
        }

        // 内置词表补齐白名单里没有的名字
        for name in tax.known_items() {
            if !whitelist.iter().any(|w| w == name) {
                whitelist.push(name.clone());
            }
        }

        let mut universe: HashSet<String> = whitelist.iter().cloned().collect();
        universe.extend(tax.artifact_sets().iter().cloned());

        Self {
            whitelist,
            universe,
            cache: RefCell::new(HashMap::new()),
        }
    }

    /// 原始 OCR 文本 → (标准名, 命中方式)；不是物品返回 `None`。
    pub fn resolve(&self, raw: &str) -> Option<(String, Hit)> {
        let s = raw.trim().trim_matches(|c: char| "！!，,。.、".contains(c));
        if s.is_empty() {
            return None;
        }
        if let Some(hit) = self.cache.borrow().get(s) {
            return hit.clone();
        }

        let tax = Taxonomy::get();
        let result = if tax.is_non_item(s) {
            None
        } else if self.universe.contains(s) {
            Some((s.to_string(), Hit::Exact))
        } else if let Some(mapped) = tax.alias_of(s) {
            Some((mapped.to_string(), Hit::Alias))
        } else {
            self.fuzzy(s)
        };

        self.cache
            .borrow_mut()
            .insert(s.to_string(), result.clone());
        result
    }

    /// 容忍 1 个 OCR 错字，但拒绝"长度差得多"和"短词乱配"。
    ///
    /// 光看编辑距离不够：`某晶蝶` 与 `草晶蝶` 的距离也只有 1，但前者是 BetterGI
    /// 脱敏后的名字（`某` 前缀），硬配成 `草晶蝶` 会把统计彻底搞错。
    /// 所以再要求**相似度**达到 difflib 等价阈值（短词更严），与旧脚本一致。
    fn fuzzy(&self, s: &str) -> Option<(String, Hit)> {
        let len = s.chars().count();
        if len < 2 {
            return None;
        }
        // 旧脚本：len<=3 用 0.80，否则 0.72
        let cutoff = if len <= 3 { 0.80 } else { 0.72 };

        for cand in &self.whitelist {
            let clen = cand.chars().count();
            if clen.abs_diff(len) > 2 {
                continue;
            }
            let Some(ratio) = one_edit_ratio(s, cand) else {
                continue;
            };
            if ratio + 1e-9 < cutoff {
                continue;
            }
            return Some((cand.clone(), Hit::Fuzzy));
        }
        None
    }
}

/// 若编辑距离 ≤ 1，返回 difflib 口径的相似度 `2M/(la+lb)`；否则 `None`。
fn one_edit_ratio(a: &str, b: &str) -> Option<f64> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > 1 {
        return None;
    }

    if la == lb {
        let diffs = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        if diffs > 1 {
            return None;
        }
        // 匹配字符数 = 长度 - 差异数
        let m = (la - diffs) as f64;
        return Some(2.0 * m / (la + lb) as f64);
    }

    let (short, long) = if la < lb { (&a, &b) } else { (&b, &a) };
    let mut i = 0;
    let mut j = 0;
    let mut diffs = 0;
    while i < short.len() && j < long.len() {
        if short[i] == long[j] {
            i += 1;
            j += 1;
        } else {
            diffs += 1;
            if diffs > 1 {
                return None;
            }
            j += 1;
        }
    }
    // 匹配数就是较短串的长度（差的那一个是插入/删除）
    let m = short.len() as f64;
    Some(2.0 * m / (la + lb) as f64)
}

fn re_artifact_tail() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(绿花|之花|鹰羽|尾羽|之羽|羽饰|时计|沙漏|怀表|之杯|金杯|银杯|头冠|头带|银冠|之冠|帽子|胸花|银莲|之沙|之时|之玉)$",
        )
        .expect("artifact tail 正则写错")
    })
}

fn re_weapon_tail() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(大剑|单手剑|双手剑|长枪|法器|猎弓|猎号|铁尖枪|无锋剑|银剑|弓|剑|枪)$")
            .expect("weapon tail 正则写错")
    })
}

fn re_loot_tail() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(号角|面具|箭簇|绘卷|刀镡|红绸|棱晶|机轴|执凭|齿轮|骨片|徽记|鸦印|花蜜|孢子|孢粉|菌核|刻像|棱镜|哨|残片|结晶|核心|髓|牙齿|利爪|指爪|鬼爪|剑柄|横脊|外骸|尾羽)$",
        )
        .expect("loot tail 正则写错")
    })
}

fn re_talent() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^「[^」]+」的(教导|指引|哲学)$").expect("talent 正则写错"))
}

fn re_seed() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(的种子|的花种|的孢子|的样本)$").expect("seed 正则写错"))
}

fn re_gem() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"^(最胜紫晶|涤净青金|燃愿玛瑙|生长碧翡|自在松石|哀叙冰玉|坚牢黄玉)(块|断片|碎屑)?$",
        )
        .expect("gem 正则写错")
    })
}

fn re_train() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(的经验|的教训|精锻用)").expect("train 正则写错"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_load() {
        let t = Taxonomy::get();
        assert_eq!(t.tab_order.first().map(String::as_str), Some("武器"));
        assert!(t.tab_order.contains(&"材料".to_string()));
        // 632 项左右的物品类型表
        assert!(t.item_types.len() > 400, "item_types 只有 {} 项", t.item_types.len());
        assert!(t.artifact_sets.len() > 40);
    }

    #[test]
    fn classify_known_items() {
        let t = Taxonomy::get();
        assert_eq!(t.classify("珊瑚真珠"), ("材料".into(), "地方特产".into()));
        assert_eq!(t.classify("墩墩桃"), ("材料".into(), "食材与炼金".into()));
        assert_eq!(t.classify("史莱姆凝液"), ("材料".into(), "怪物掉落".into()));
        assert_eq!(t.classify("初生的浊水幻灵"), ("材料".into(), "怪物掉落".into()));
    }

    #[test]
    fn classify_falls_back_by_rule() {
        let t = Taxonomy::get();
        // 未知名字 → 材料·其他，而不是丢弃
        assert_eq!(t.classify("完全不存在的物品名"), ("材料".into(), "其他".into()));
        // 未收录但名字带"矿"
        assert_eq!(t.classify("某种新矿石"), ("材料".into(), "矿物".into()));
        // 带"鱼"结尾
        assert_eq!(t.classify("新品种鱼"), ("材料".into(), "鱼类".into()));
    }

    #[test]
    fn resolver_handles_exact_alias_fuzzy_and_non_item() {
        let r = Resolver::new(None);
        assert_eq!(r.resolve("珊瑚真珠"), Some(("珊瑚真珠".into(), Hit::Exact)));
        // 别名：错字映射到正确物品
        assert_eq!(r.resolve("敦墩桃"), Some(("墩墩桃".into(), Hit::Alias)));
        // 非物品交互（NPC/对话）必须被丢弃
        assert_eq!(r.resolve("对话"), None);
        assert_eq!(r.resolve("调查"), None);
        // 空/纯标点
        assert_eq!(r.resolve("  "), None);
        assert_eq!(r.resolve("！"), None);
    }

    #[test]
    fn resolver_fuzzy_tolerates_one_typo() {
        let r = Resolver::new(None);
        // 「墩墩」少一个字 → 相似度 0.8 达到短词阈值，模糊命中
        match r.resolve("墩墩") {
            Some((name, hit)) => {
                assert_eq!(name, "墩墩桃");
                assert_eq!(hit, Hit::Fuzzy);
            }
            None => panic!("应能模糊命中墩墩桃"),
        }
    }

    /// 脱敏名（`某XX`）与真实物品只差一个字，但相似度不够，**不能**硬配——
    /// 否则统计里会凭空出现一堆"草晶蝶"。
    #[test]
    fn resolver_rejects_masked_names() {
        let r = Resolver::new(None);
        assert_eq!(r.resolve("某晶蝶"), None, "脱敏名不该被当成草晶蝶/冰晶蝶");
        assert_eq!(r.resolve("某晶蝶").is_none(), true);
    }

    #[test]
    fn resolver_rejects_short_noise() {
        let r = Resolver::new(None);
        // 单字不参与模糊匹配，避免把任意单字配成物品
        assert_eq!(r.resolve("晶"), None);
    }

    #[test]
    fn edit_ratio_matches_difflib_behaviour() {
        // 长度 3 的一个替换：2*2/6 = 0.667，低于短词阈值 0.80
        assert!((one_edit_ratio("某晶蝶", "草晶蝶").unwrap() - 2.0 / 3.0).abs() < 1e-9);
        // 长度 5 的一个替换：2*4/10 = 0.8，高于 0.72
        assert!((one_edit_ratio("珊瑚真珠呀", "珊瑚真珠珠").unwrap() - 0.8).abs() < 1e-9);
        // 差 2 个字符 → None
        assert_eq!(one_edit_ratio("墩墩桃", "桃墩墩"), None);
        // 长度差 2 → None
        assert_eq!(one_edit_ratio("墩墩桃", "墩"), None);
    }
}
