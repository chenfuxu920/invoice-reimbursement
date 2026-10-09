//! Layer 2：站名取值（地铁/网约车行程单的「进站 / 出站」）。
//!
//! 为什么标签和词法写在同一处：站名的**词法终止符集合是由对侧标签定义的**。
//! 天府通把进出站放进同一个单元格（`进站：省体育馆~出站：花牌坊`），
//! 若取值只停空白与 `~`，遇到没有分隔符的
//! `进站：A出站：B` 就会把两站吃成一个。所以「进/出」本身就是词法的一部分，
//! 拆成「Layer 1 找标签 + Layer 2 取值」两半反而会丢掉这个约束。
//!
//! 历史：同一组模式在 `itinerary_parser` 里散落 3 处、共 7 个站点，
//! 其中 `parse_itinerary_from_tables` 的两处退化成了 `[^\s~]+`（不含对侧标签首字），
//! 与另外 5 处不一致——边界收紧后统一。

use regex::Regex;
use std::sync::OnceLock;

/// 站名取值词法：到空白、`~`、或对侧标签首字（`进` / `出`）为止。
///
/// 同时排除 `进` 与 `出`（而不只是对侧那一个）是有意的保守选择：
/// 站名不长，多一个终止符只会截短、不会越界；写成非对称的两种词法
/// 正是此前 7 个站点互不一致的成因。
pub const STATION: &str = r"[^\s~进出]+";

fn board_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!(r"进站[：:]\s*({STATION})")).unwrap())
}

fn alight_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!(r"出站[：:]\s*({STATION})")).unwrap())
}

/// 简写「站：XX」——天府通里 `5站：天宇路` 这种「金额与标签粘连」的形态。
/// 前导 `(?:^|[^进出])` 防止它把完整的「进站：」「出站：」再匹配一遍。
fn alight_short_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(&format!(r"(?:^|[^进出])站[：:]\s*({STATION})")).unwrap())
}

fn capture(re: &Regex, text: &str) -> Option<String> {
    re.captures(text).map(|c| c[1].to_string())
}

/// 进站名（`进站：XX`）。找不到返回 `None`。
pub fn board(text: &str) -> Option<String> {
    capture(board_re(), text)
}

/// 出站名，**只认完整标签** `出站：XX`。
/// 与 [`alight`] 分开是因为两处调用点的容许度不同：行程单表格的「终点」列
/// 只该出现完整标签，放宽到简写会把列内的 `地铁站：` 之类误当终点。
pub fn alight_full(text: &str) -> Option<String> {
    capture(alight_re(), text)
}

/// 出站名：先试完整的 `出站：XX`，再试简写的 `站：XX`。
pub fn alight(text: &str) -> Option<String> {
    alight_full(text).or_else(|| capture(alight_short_re(), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_board_and_alight_with_tilde() {
        let s = "进站：省体育馆~出站：花牌坊";
        assert_eq!(board(s).as_deref(), Some("省体育馆"));
        assert_eq!(alight(s).as_deref(), Some("花牌坊"));
    }

    #[test]
    fn test_adjacent_labels_without_separator() {
        // 没有 `~` 也没有空格时必须靠对侧标签首字断开，
        // 否则 `进站：A出站：B` 会被取成 `A出站：B`（旧 `[^\s~]+` 的缺陷）
        let s = "进站：天宇路出站：花牌坊";
        assert_eq!(board(s).as_deref(), Some("天宇路"));
        assert_eq!(alight(s).as_deref(), Some("花牌坊"));
        // 断言退化版本的失败形态确实是这个（防止以后把 `进/出` 从字符类里去掉）
        assert!(
            !board(s).unwrap().contains("出站"),
            "站名取值不得跨越对侧标签"
        );
    }

    #[test]
    fn test_station_lexer_does_not_stop_at_digits() {
        // 词法只认空白 / `~` / 对侧标签首字——编号、字母都属于站名本身
        // （`花牌坊APP` 这类带尾缀的形态必须整段保留）
        assert_eq!(board("进站：天宇路2").as_deref(), Some("天宇路2"));
        assert_eq!(alight("出站：花牌坊APP").as_deref(), Some("花牌坊APP"));
    }

    #[test]
    fn test_alight_short_form_with_glued_amount() {
        // 天府通「金额与标签粘连」：`5站：天宇路`
        assert_eq!(alight("花牌坊 ~ 出 支付宝2 地铁 4463 10:58:13 5站：天宇路 APP").as_deref(), Some("天宇路"));
        // 简写模式不得把完整的「进站：」当成「站：」
        assert_eq!(alight("进站：成都东客站"), None);
    }

    #[test]
    fn test_spaced_labels() {
        let s = "进站：成都东客站 支付宝1 地铁 4503 20:04:43 3~ 出站：牛王庙 APP";
        assert_eq!(board(s).as_deref(), Some("成都东客站"));
        assert_eq!(alight(s).as_deref(), Some("牛王庙"));
    }

    #[test]
    fn test_no_station_returns_none() {
        assert_eq!(board("1 专车 04-22 21:30 12.90"), None);
        assert_eq!(alight("1 专车 04-22 21:30 12.90"), None);
    }
}
