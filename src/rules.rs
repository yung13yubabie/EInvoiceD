//! 進項判斷規則：品名關鍵字和賣方行業關鍵字。存成 rules.json，可在程式裡改。

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub kw: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub account: String,
}

fn r(kw: &str, reason: &str, account: &str) -> Rule {
    Rule { kw: kw.into(), reason: reason.into(), account: account.into() }
}

fn many(kws: &str, reason: &str, account: &str) -> Vec<Rule> {
    kws.split_whitespace().map(|k| r(k, reason, account)).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rules {
    /// 品名有這些字：不能扣（先比對，趨近不能扣的優先）
    pub item_no: Vec<Rule>,
    /// 品名有這些字：人工判斷
    pub item_manual: Vec<Rule>,
    /// 品名有這些字：可扣
    pub item_yes: Vec<Rule>,
    /// 品名太模糊的字（只用來寫原因，接著去查賣方行業）
    pub vague: Vec<String>,
    /// 賣方行業名稱或賣方名稱有這些字：不能扣
    pub seller_no: Vec<Rule>,
    /// 賣方行業名稱或賣方名稱有這些字：人工判斷
    pub seller_manual: Vec<Rule>,
    /// 賣方行業名稱或賣方名稱有這些字：可扣
    pub seller_yes: Vec<Rule>,
    /// 品名有這些字算成本，其他算費用
    pub cost: Vec<String>,
    /// 單一品項金額（未稅）達這個數字，標成可能是固定資產
    pub asset_threshold: i64,
    /// 平台上買受人註記「得抵扣」但規則判斷不能扣時，改成人工判斷（false 就照規則判不能扣）
    pub mark_conflict_to_manual: bool,
}

impl Default for Rules {
    fn default() -> Self {
        let mut item_no = Vec::new();
        item_no.extend(many("禮盒 禮品 禮券 禮物 贈品 喜餅 月餅 花籃 花束 盆花 蘭花 紅包 賀禮 伴手禮", "交際應酬用（營業稅法第19條）", "交際費"));
        item_no.extend(many("紅酒 白酒 啤酒 洋酒 威士忌 高粱 清酒 葡萄酒 香檳 調酒 菸 香菸", "交際應酬或個人用（營業稅法第19條）", "交際費"));
        item_no.extend(many(
            "餐廳 餐館 小吃 便當 餐盒 套餐 餐點 餐費 餐飲 午餐 晚餐 早餐 宵夜 飯糰 炒飯 燴飯 滷肉飯 麵包 吐司 蛋糕 點心 甜點 餅乾 零食 糖果 洋芋片 泡麵 堅果 \
             飲料 咖啡 拿鐵 美式 奶茶 紅茶 綠茶 烏龍 果汁 豆漿 牛奶 鮮奶 冰品 霜淇淋 水果 披薩 漢堡 薯條 雞排 火鍋 燒肉 壽司 牛排",
            "飲食，屬酬勞員工或交際（營業稅法第19條）",
            "伙食費",
        ));
        item_no.extend(many("旅遊 尾牙 春酒 聚餐 電影票 門票 健身 按摩 SPA 卡拉OK KTV", "員工福利或個人消費（營業稅法第19條）", "職工福利"));
        item_no.extend(many(
            "汽油 無鉛 加油 停車 臨停 車位 洗車 汽車保養 汽車美容 機油 輪胎 通行費 ETC 驗車",
            "可能是自用乘人小汽車的費用（營業稅法第19條）",
            "交通費",
        ));
        item_no.extend(many("化妝品 保養品 香水 面膜 服飾 衣服 外套 上衣 長袖 短袖 襯衫 T恤 褲 裙 洋裝 帽子 毛帽 鴨舌帽 襪 鞋 包包 珠寶 精品 玩具", "非供本業使用的個人物品（營業稅法第19條）", "其他費用"));
        let mut item_manual = Vec::new();
        item_manual.extend(many("柴油", "柴油：貨車可扣，自用乘人小汽車不能扣", "運費"));
        item_manual.extend(many("住宿 房費 機票 高鐵 車票", "出差可扣，旅遊不能扣", "旅費"));
        item_manual.extend(many("手機 冰箱 電視 洗衣機 烘衣機 吸塵器 免治 馬桶 床墊 沙發 家具", "要看是公司用還是個人用", "雜項購置"));
        item_manual.extend(many("儲值 點數 購物金 會員費 年費", "儲值或點數，要看實際用途", "其他費用"));
        let mut item_yes = Vec::new();
        item_yes.extend(many("文具 原子筆 筆記本 資料夾 影印紙 A4 碳粉 墨水 釘書 膠帶 便利貼 信封 印章 名片", "", "文具用品"));
        item_yes.extend(many("電話費 電信 網路費 寬頻 光纖 簡訊 通訊費", "", "郵電費"));
        item_yes.extend(many("電費 水費 瓦斯費 天然氣", "", "水電瓦斯費"));
        item_yes.extend(many("租金 房租 租賃 場地費", "", "租金支出"));
        item_yes.extend(many("維修 修理 修繕 保養 檢修 更換 安裝費", "", "修繕費"));
        item_yes.extend(many("顧問 服務費 管理費 清潔 保全 人力 派遣 外包 設計費 規費 代辦 勞務 技術服務", "", "勞務費"));
        item_yes.extend(many("廣告 刊登 行銷 宣傳 印刷 傳單 看板", "", "廣告費"));
        item_yes.extend(many("運費 物流 快遞 宅配 貨運 搬運", "", "運費"));
        item_yes.extend(many("軟體 授權 雲端 主機 網域 電腦 筆電 螢幕 印表機 滑鼠 鍵盤 硬碟 路由器 交換器 UPS", "", "資訊設備"));
        item_yes.extend(many("清潔劑 洗手乳 衛生紙 擦手紙 垃圾袋 酒精 消毒", "", "雜項購置"));
        item_yes.extend(many("監視器 攝影機 對講機 感應器 門禁 警報 消防 滅火器 制服", "", "雜項購置"));
        item_yes.extend(many("報紙 雜誌 書籍 訂閱", "", "書報雜誌"));
        item_yes.extend(many("五金 工具 材料 零件 耗材 配件 電線 燈管 燈泡", "", "雜項購置"));
        let vague = "商品 貨品 一批 雜項 其他 品名 物品 日用品 費用 消費 銷售 貨款 雜支 代收 項目 明細"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut seller_no = Vec::new();
        seller_no.extend(many(
            "餐館 餐廳 小吃 飲料 咖啡 便當 早餐 速食 烘焙 麵包 糕餅 食品 茶 冰 飲酒 酒吧 酒館 夜店",
            "賣方是餐飲食品業，趨近不能扣",
            "伙食費",
        ));
        seller_no.extend(many("美容 美髮 美甲 按摩 三溫暖 健身 遊樂 旅行 電影 遊戲 視聽歌唱 KTV", "賣方是休閒娛樂業，趨近不能扣", "職工福利"));
        seller_no.extend(many("加油 停車 洗車 汽車美容 嘟嘟房", "賣方是加油或停車業，可能是自用乘人小汽車費用", "交通費"));
        seller_no.extend(many("花卉 花店 珠寶 銀樓 服飾 化妝品 菸酒 禮品", "賣方行業趨近交際或個人用品", "交際費"));
        let mut seller_manual = Vec::new();
        seller_manual.extend(many("百貨 購物中心 量販 超級市場 超市 便利商店 零售 雜貨", "賣方什麼都賣，要看實際品項", "雜項購置"));
        seller_manual.extend(many("旅館 飯店 旅宿 民宿 住宿", "住宿：出差可扣，旅遊不能扣", "旅費"));
        seller_manual.extend(many("家電 電器 通訊器材 藥局 藥品 家具 居家", "要看是公司用還是個人用", "雜項購置"));
        let mut seller_yes = Vec::new();
        seller_yes.extend(many("文具 書局 影印 印刷 辦公", "", "文具用品"));
        seller_yes.extend(many("電信 電力 自來水 天然氣 瓦斯", "", "水電瓦斯費"));
        seller_yes.extend(many("會計 律師 記帳 顧問 保全 人力派遣 清潔 管理維護 公寓大廈管理", "", "勞務費"));
        seller_yes.extend(many("物流 貨運 快遞 倉儲 搬家", "", "運費"));
        seller_yes.extend(many("資訊 軟體 電腦 網路 系統", "", "資訊設備"));
        seller_yes.extend(many("廣告 行銷 設計", "", "廣告費"));
        seller_yes.extend(many("五金 建材 機電 冷凍空調 水電工程 裝修 營造 工程 修理 維修", "", "修繕費"));
        seller_yes.extend(many("不動產租賃", "", "租金支出"));
        let cost = "進貨 原料 材料 物料 零件 半成品 加工 代工 外包 工程款 派遣".split_whitespace().map(String::from).collect();
        Rules {
            item_no,
            item_manual,
            item_yes,
            vague,
            seller_no,
            seller_manual,
            seller_yes,
            cost,
            asset_threshold: 80_000,
            mark_conflict_to_manual: true,
        }
    }
}

impl Rules {
    pub fn load(path: &std::path::Path) -> Rules {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, s).map_err(|e| e.to_string())
    }
}

/// First rule whose keyword appears in `text` (case-insensitive for ASCII).
pub fn find<'a>(rules: &'a [Rule], text: &str) -> Option<&'a Rule> {
    let t = text.to_uppercase();
    rules.iter().find(|r| !r.kw.trim().is_empty() && t.contains(&r.kw.trim().to_uppercase()))
}

/// Rules as editable text: one per line, "關鍵字 | 原因 | 科目".
pub fn to_text(rules: &[Rule]) -> String {
    rules.iter().map(|r| format!("{} | {} | {}", r.kw, r.reason, r.account)).collect::<Vec<_>>().join("\n")
}

pub fn from_text(s: &str) -> Vec<Rule> {
    s.lines()
        .filter_map(|l| {
            let mut p = l.split('|').map(str::trim);
            let kw = p.next()?.to_string();
            if kw.is_empty() {
                return None;
            }
            Some(Rule { kw, reason: p.next().unwrap_or("").to_string(), account: p.next().unwrap_or("").to_string() })
        })
        .collect()
}

/// Splits a product name into word groups, dropping bracketed marketing text
/// (【店名】、[促銷]、（規格）…) and anything that isn't a letter, digit or CJK character.
pub fn segments(name: &str) -> Vec<String> {
    let mut depth = 0i32;
    let mut cleaned = String::new();
    for c in name.chars() {
        match c {
            '【' | '[' | '（' | '(' | '「' | '『' | '<' | '〔' | '［' => {
                depth += 1;
                cleaned.push(' ');
            }
            '】' | ']' | '）' | ')' | '」' | '』' | '>' | '〕' | '］' => {
                depth = (depth - 1).max(0);
                cleaned.push(' ');
            }
            _ if depth > 0 => {}
            _ => cleaned.push(c),
        }
    }
    // split on punctuation and spaces, and where Latin letters/digits meet Chinese (範例牌A4紙 → 範例牌 A4 紙)
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_ascii = None;
    for c in cleaned.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur_ascii = None;
            continue;
        }
        let a = c.is_ascii();
        if cur_ascii.is_some_and(|x| x != a) {
            out.push(std::mem::take(&mut cur));
        }
        cur_ascii = Some(a);
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// What may follow a keyword and still leave the keyword as the item's subject
/// (清潔「服務費」, 影印紙「5包」); anything else after it (清潔「鹽」) makes the keyword a modifier.
fn tail_ok(rest: &str) -> bool {
    const SUFFIX: [&str; 23] = [
        "收入", "服務費", "費用", "服務", "用品", "工程款", "工程", "耗材", "用具", "設備", "系統", "方案", "合約", "作業", "維護", "處理", "費", "劑", "組", "款", "案", "包", "箱",
    ];
    let mut r = rest;
    loop {
        if r.is_empty() {
            return true;
        }
        if let Some(s) = SUFFIX.iter().find(|s| r.starts_with(**s)) {
            r = &r[s.len()..];
            continue;
        }
        let c = r.chars().next().unwrap();
        if c.is_ascii_alphanumeric() || "一二三四五六七八九十百千兩第張包盒箱個支組入瓶罐卷捲片件台式份次月期年匣夾機器帶膜卡套架筒桶布刷袋粉液".contains(c) {
            r = &r[c.len_utf8()..];
            continue;
        }
        return false;
    }
}

/// A keyword hit in `name`: the rule, and whether the keyword is the item's subject
/// (last word of a group, or followed only by a fee/unit word) rather than a modifier.
pub fn find_subject<'a>(rules: &'a [Rule], name: &str) -> Option<(&'a Rule, bool)> {
    let segs: Vec<String> = segments(name).iter().map(|s| s.to_uppercase()).collect();
    let mut first: Option<&Rule> = None;
    for r in rules {
        let kw = r.kw.trim().to_uppercase();
        if kw.is_empty() {
            continue;
        }
        for s in &segs {
            if let Some(p) = s.rfind(&kw) {
                if tail_ok(&s[p + kw.len()..]) {
                    return Some((r, true));
                }
                first.get_or_insert(r);
            }
        }
    }
    first.map(|r| (r, false))
}

#[cfg(test)]
mod subject_tests {
    use super::*;
    #[test]
    fn subject_or_modifier() {
        let r = Rules::default();
        let s = |n: &str| find_subject(&r.item_yes, n).map(|(h, head)| (h.kw.clone(), head));
        assert_eq!(s("辦公室清潔服務費").map(|x| x.1), Some(true));
        assert_eq!(s("碳粉匣").map(|x| x.1), Some(true));
        assert_eq!(s("A4 影印紙 5包").map(|x| x.1), Some(true));
        assert_eq!(s("【某某海鹽】天然 多功能清潔鹽 去油去污 廚房浴室 500g"), Some(("清潔".into(), false)));
        assert_eq!(s("【範例店】除臭清潔噴霧 浴室/廚房/500ml"), Some(("清潔".into(), false)));
        assert_eq!(s("冷氣維修"), Some(("維修".into(), true)));
        assert_eq!(s("範例牌A4影印紙").map(|x| x.1), Some(true));
        assert_eq!(s("鐵捲門安裝費第二期").map(|x| x.1), Some(true));
        assert_eq!(s("多功能清潔鹽").map(|x| x.1), Some(false));
        assert_eq!(s("電費"), Some(("電費".into(), true)));
        assert_eq!(s("行動電話費"), Some(("電話費".into(), true)));
        assert_eq!(s("【清潔用品】玫瑰香皂"), None);
    }
}
