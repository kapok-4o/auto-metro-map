//! Break a name written only in Han characters at a word boundary.
//! Signs start the second row with a facility, a road or a gate. A name
//! without such an ending keeps one row. Cutting through a word or a
//! transliteration reads worse than a long line.
use std::sync::OnceLock;

const PLACES: &str = "
火车站 汽车站 高铁站 客运站 客运港 客运中心 长途汽车站 地铁站 车站 客站 枢纽 交通枢纽 换乘中心 航站楼 候机楼 机场 国际机场 码头 渡口 口岸 港口
公园 森林公园 湿地公园 体育公园 中央公园 郊野公园 文化公园 主题公园 遗址公园 植物园 动物园 花园 家园 风景区 景区 旅游区 度假区 度假村 游乐园 欢乐谷 海洋馆 乐园
广场 城市广场 万达广场 中心 会展中心 博览中心 展览中心 体育中心 奥体中心 行政中心 文化中心 艺术中心 市民中心 商务中心 金融中心 购物中心 国际中心 医学中心
医疗中心 服务中心 活动中心 游客中心 科技中心 会议中心 创新中心 科学中心 研发中心 物流中心 商贸中心 青少年中心
金融城 商务区 开发区 高新区 保税区 自贸区 工业区 示范区 实验区 产业园 工业园 科技园 软件园 创意园 创业园 创新园 文化园 物流园 科学园 生态园 产业基地 总部基地 基地 总部
大学 学院 工业大学 理工大学 科技大学 师范大学 交通大学 农业大学 财经大学 民族大学 医科大学 中医药大学 外国语大学 政法大学 传媒大学 职业学院 技术学院 医学院 师范学院
大学城 高教园 高教园区 高教城 科学城 科教城 航天城 校区 中学 小学 一中 二中 党校 学校
医院 人民医院 中医院 中医医院 儿童医院 妇幼医院 肿瘤医院 协和医院 中心医院 总医院 妇幼保健院
博物馆 博物院 图书馆 美术馆 科技馆 展览馆 体育馆 体育场 纪念馆 纪念堂 文化馆 文化宫 少年宫 青少年宫 艺术宫 大剧院 歌剧院 剧院 音乐厅 艺术馆 规划馆 档案馆 大会堂 会堂
游泳馆 网球场 足球场 电视台 电视塔 大厦 国会大厦 大楼 宾馆 饭店 酒店 委员会 博览园 政府 区政府 市政府 县政府 镇政府 市政厅 法院 海关 银行
大道 大街 公路 立交 立交桥 大桥 高架桥 铁路桥 隧道 胡同 步行街 商业街 老街 古街 街道 社区 小区 新城 新区 新村 新都 新天地 古城 古镇 小镇 地铁小镇 水乡
汽车城 影视城 服装城 家居城 建材城 商贸城 国际城 商业城 生态城 智慧城 创新港 奥特莱斯 市场 批发市场 农贸市场 花卉市场 水库 湿地 半岛 三角洲 沙滩 海滩 温泉 陵园 烈士陵园 故居 遗址 圆环 车辆段 国际社区
火車站 車站 廣場 醫院 大學 體育館 體育場 體育中心 機場 國際機場 航廈 碼頭 園區 科學園區 軟體園區 市場 夜市 國中 國小 高中 展覽館 圖書館 博物館 美術館 運動公園 區公所
議事堂 市役所 区役所 県庁 空港 病院 神社 動物園 競馬場 球場 車庫 工業団地 本町 新町 丁目";

// These can open a compound that another facility word completes,
// as in 白云站 or 人民广场. Keep the whole compound on the second row.
const OPENINGS: &str = "人民 文化 科技 科技园 会展 新城 高新 世纪 铁路 白云 青山 东湖 西湖 南湖 北湖";

fn words(table: &'static str, cell: &'static OnceLock<Vec<Vec<char>>>) -> &'static [Vec<char>] {
    cell.get_or_init(|| {
        let mut words: Vec<Vec<char>> = table.split_whitespace().map(|w| w.chars().collect()).collect();
        words.sort_by_key(|w| std::cmp::Reverse(w.len()));
        words
    })
}

fn places() -> &'static [Vec<char>] {
    static WORDS: OnceLock<Vec<Vec<char>>> = OnceLock::new();
    words(PLACES, &WORDS)
}

fn openings() -> &'static [Vec<char>] {
    static WORDS: OnceLock<Vec<Vec<char>>> = OnceLock::new();
    words(OPENINGS, &WORDS)
}

fn bearing(c: char) -> bool {
    "东西南北東".contains(c)
}

// 东门, 西口, 北区, 南站, 西桥
fn gate(rest: &[char]) -> bool {
    matches!(rest, [a, b] if bearing(*a) && "门門口区區站桥橋关關".contains(*b))
}

fn place(rest: &[char]) -> Option<usize> {
    places().iter().find(|w| rest.starts_with(w)).and_then(|w| {
        let tail = &rest[w.len()..];
        let ends = tail.is_empty() || gate(tail) || matches!(tail, [c] if "东西南北中前東".contains(*c));
        ends.then_some(w.len())
    })
}

// 南路, 中街, 十二路, 东大街, 三丁目, 大道东
fn road(rest: &[char]) -> bool {
    let numbered = rest.iter().take_while(|&&c| "东西南北東中一二三四五六七八九十百".contains(c)).count();
    let mut tail = &rest[numbered..];
    if let [head @ .., last] = tail {
        if "东西南北東中".contains(*last) {
            tail = head;
        }
    }
    let tail: String = tail.iter().collect();
    numbered > 0 && ["路", "街", "道", "条", "條", "大道", "大街", "马路", "馬路", "丁目", "胡同"].contains(&tail.as_str())
}

fn strength(left: &[char], right: &[char]) -> Option<usize> {
    let settled = |words: &[Vec<char>]| words.iter().any(|w| left.ends_with(w));
    let compound = |r: &[char]| matches!(r, ['站']) || gate(r) || place(r).is_some();
    if openings().iter().any(|w| right.strip_prefix(w.as_slice()).is_some_and(compound)) {
        return Some(4);
    }
    if let Some(k) = place(right) {
        return Some(k);
    }
    if bearing(right[0]) {
        let rest: String = right[1..].iter().collect();
        if rest == "客站" || (rest == "广场" || rest == "廣場") && matches!(left.last(), Some('站')) {
            return Some(3);
        }
    }
    if road(right) {
        return Some(2);
    }
    // 广州 / 东站, but 天安门东 + 站
    let bound = right[1] == '站' && left.last().is_some_and(|c| "门門路街道桥橋口".contains(*c));
    if gate(right) && !bound {
        return Some(if settled(places()) { 3 } else { 2 });
    }
    // 国王十字 / 圣潘克拉斯
    (right[0] == '圣' && left.len() >= 3 && right.len() >= 3).then_some(2)
}

/// Whether the name has no letters, digits or separators of its own.
pub(super) fn only(text: &str) -> bool {
    text.chars().all(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
}

pub(super) fn rows(text: &str) -> Option<[&str; 2]> {
    let chars: Vec<_> = text.chars().collect();
    let n = chars.len();
    // A cut must not pass through a longer word such as 火车站 or 体育中心.
    let mut inside = vec![false; n];
    for i in 0..n {
        if let Some(w) = places().iter().find(|w| chars[i..].starts_with(w)).filter(|w| w.len() > 2) {
            inside[i + 1..i + w.len()].fill(true);
        }
    }
    let cut = (2..n.saturating_sub(1))
        .filter(|&i| !inside[i])
        .filter_map(|i| {
            let k = strength(&chars[..i], &chars[i..])?;
            Some((2 * n.abs_diff(2 * i) as isize - k as isize, i))
        })
        .min()?
        .1;
    let (a, b) = text.split_at(text.char_indices().nth(cut)?.0);
    Some([a, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_start_with_a_facility_a_road_or_a_gate() {
        for name in [
            "花都/汽车城",
            "沙河/高教园",
            "丽泽/商务区",
            "回龙观/东大街",
            "奥林匹克/森林公园",
            "北京大学/东门",
            "清华东路/西口",
            "凤城/十二路",
            "中山/八路",
            "广州/白云站",
            "广州/火车站",
            "成都/东客站",
            "太原站/西广场",
            "兰州西站/北广场",
            "东四/十条",
            "白云/大道北",
            "白云/文化广场",
            "东部/科技园大道",
            "昌平/东关",
            "六本木/一丁目",
            "国会/議事堂前",
            "皮卡迪利/圆环",
            "国王十字/圣潘克拉斯",
        ] {
            let word = name.replace('/', "");
            assert_eq!(rows(&word).map(|r| r.join("/")).as_deref(), Some(name));
        }
    }

    #[test]
    fn names_without_a_boundary_keep_one_row() {
        for name in [
            "天安门东",
            "天安门东站",
            "立水桥南",
            "白石桥南",
            "建国门外",
            "南锣鼓巷",
            "张自忠路",
            "体育中心南",
            "省博物馆",
            "市儿童医院",
            "兰开斯特门",
            "威斯敏斯特",
            "圣约翰伍德",
            "火车站",
            "公园",
        ] {
            assert_eq!(rows(name), None, "{name}");
        }
    }
}
