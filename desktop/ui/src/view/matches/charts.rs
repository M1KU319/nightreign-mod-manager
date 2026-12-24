use leptos::prelude::*;
use nightferry_contract::{MatchReport, MatchStats};

use super::player_label;

/// 从正上方顺时针绘制。每个扇区只有自己的路径，点击不会命中其他成员的圆弧。
pub(super) fn sectors<K>(
    values: impl IntoIterator<Item = (K, u32)>,
    total: u32,
) -> impl Iterator<Item = (K, String)> {
    let point = move |value: u32| {
        let angle = std::f64::consts::TAU * f64::from(value) / f64::from(total);
        let (sin, cos) = angle.sin_cos();
        let (x, y) = (60.0 + 49.0 * sin, 60.0 - 49.0 * cos);
        format!("{x:.4} {y:.4}")
    };
    let mut start = 0;
    values.into_iter().filter_map(move |(key, size)| {
        if size == 0 || total == 0 {
            return None;
        }
        let path = if size == total {
            // SVG 单条弧线的起终点重合时不绘制，完整圆环需分两段。
            "M 60 11 A 49 49 0 0 1 60 109 A 49 49 0 0 1 60 11 Z".to_owned()
        } else {
            let large = u8::from(size > total / 2);
            let from = point(start);
            let to = point(start + size);
            format!("M {from} A 49 49 0 {large} 1 {to}")
        };
        start += size;
        Some((key, path))
    })
}

pub(super) fn outcomes(stats: &MatchStats) -> impl IntoView + use<> {
    let counts = [
        ("victory", stats.victories),
        ("defeat", stats.defeats),
        ("abandoned", stats.abandoned),
    ];
    let total = stats.victories + stats.defeats + stats.abandoned;
    let slices = sectors(counts, total)
        .map(|(kind, path)| view! { <path data-outcome=kind d=path></path> })
        .collect_view();
    view! {
        <div class="match-outcomes">
            <dt>"总场次"</dt>
            <dd>{total}
                {(total > 0).then(|| view! {
                    <svg viewBox="0 0 120 120" fill="none" aria-hidden="true">{slices}</svg>
                })}
            </dd>
            <dd>
                <span data-outcome="victory">{format!("{} 胜", stats.victories)}</span>
                " · "
                <span data-outcome="defeat">{format!("{} 负", stats.defeats)}</span>
                " · "
                <span data-outcome="abandoned">{format!("{} 退出", stats.abandoned)}</span>
            </dd>
        </div>
    }
}

/// 两张图共用队伍顺序。悬停只预览，移开后回到上次点击的成员。
#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub selected: RwSignal<usize>,
    pub hovered: RwSignal<Option<usize>>,
    pub active: Memo<usize>,
}

impl Selection {
    pub fn new() -> Self {
        let selected = RwSignal::new(0);
        let hovered = RwSignal::new(None);
        let active = Memo::new(move |_| hovered.get().unwrap_or_else(|| selected.get()));
        Self {
            selected,
            hovered,
            active,
        }
    }

    pub fn choose(self, index: usize) {
        self.hovered.set(None);
        self.selected.set(index);
    }
}

pub(super) fn percentage(permille: u16) -> String {
    format!("{}.{}%", permille / 10, permille % 10)
}

pub(super) fn breakdown(report: &MatchReport, selection: Selection) -> impl IntoView + use<> {
    let players = &report.record.result.players;
    let names: Vec<_> = players
        .iter()
        .enumerate()
        .map(|(i, player)| {
            if players.iter().filter(|p| p.name == player.name).count() > 1 {
                format!("{} · {}", player_label(i), player.name)
            } else {
                player.name.clone()
            }
        })
        .collect();
    let output = pie(
        "输出占比",
        &report.shares_permille,
        report.team_damage,
        players.iter().any(|p| p.damage.is_some()),
        selection,
    );
    let taken = pie(
        "承伤占比",
        &report.taken_shares_permille,
        report.team_damage_taken,
        players.iter().any(|p| p.damage_taken.is_some()),
        selection,
    );
    view! {
        <div class="damage-charts" role="group" aria-label="本局队伍占比">
            <div class="chart-member" data-player=move || selection.active.get()>
                <span class="member-dot" aria-hidden="true"></span>
                <b>{move || names.get(selection.active.get()).cloned().unwrap_or_default()}</b>
            </div>
            {output}
            {taken}
        </div>
    }
}

fn pie(
    label: &'static str,
    shares: &[Option<u16>],
    total: Option<u64>,
    recorded: bool,
    selection: Selection,
) -> impl IntoView + use<> {
    // 与明细共用宿主分配好的千分比。零占比不画扇区，也不改变之后的成员配色。
    let sizes = shares.iter().map(|v| u32::from(v.unwrap_or(0))).enumerate();
    let slices = sectors(sizes, 1000)
        .map(|(index, path)| {
            view! {
                <path class="damage-slice" d=path
                    data-player=index class:active=move || selection.active.get() == index
                    on:mouseenter=move |_| selection.hovered.set(Some(index))
                    on:mouseleave=move |_| selection.hovered.set(None)
                    on:click=move |_| selection.choose(index)
                ></path>
            }
        })
        .collect_view();
    let unavailable = match total {
        Some(0) => "合计为 0",
        None if !recorded => "未记录",
        _ => "数据不全",
    };
    let values: Vec<_> = shares.iter().map(|v| v.map(percentage)).collect();
    view! {
        <figure class="damage-pie" class:unavailable=total.unwrap_or(0) == 0>
            <svg viewBox="0 0 120 120" aria-hidden="true" fill="none">
                <circle class="pie-track" cx="60" cy="60" r="49"></circle>
                {slices}
            </svg>
            <figcaption>
                <span>{label}</span>
                <strong>{move || values.get(selection.active.get()).cloned().flatten()
                    .unwrap_or_else(|| unavailable.to_owned())}</strong>
            </figcaption>
        </figure>
    }
}

#[cfg(test)]
mod tests {
    use super::{percentage, sectors};

    #[test]
    fn empty_chart_has_no_visible_slice() {
        assert_eq!(sectors([(0, 0), (1, 0)], 0).count(), 0);
        assert_eq!(sectors([(0, 0), (1, 0)], 1000).count(), 0);
    }

    #[test]
    fn solo_member_gets_a_full_circle_even_when_others_have_zero() {
        let arcs = sectors([(0, 0), (1, 1000), (2, 0)], 1000).collect::<Vec<_>>();
        assert_eq!(arcs.len(), 1);
        assert_eq!(arcs[0].0, 1);
        assert_eq!(arcs[0].1.matches(" A ").count(), 2);
        assert!(arcs[0].1.ends_with('Z'));
    }

    #[test]
    fn unequal_slices_share_endpoints_and_keep_member_order() {
        let arcs = sectors([(0, 250), (1, 0), (2, 750)], 1000).collect::<Vec<_>>();
        assert_eq!(arcs.len(), 2);
        assert_eq!(arcs[0].0, 0);
        assert_eq!(arcs[1].0, 2);
        assert_eq!(
            arcs[0].1,
            "M 60.0000 11.0000 A 49 49 0 0 1 109.0000 60.0000"
        );
        assert_eq!(
            arcs[1].1,
            "M 109.0000 60.0000 A 49 49 0 1 1 60.0000 11.0000"
        );
        // 总览使用实际场次作分母，同样的比例应画出同样的弧线。
        assert_eq!(arcs, sectors([(0, 1), (2, 3)], 4).collect::<Vec<_>>());
    }

    #[test]
    fn label_keeps_the_same_precision_as_the_report() {
        assert_eq!(percentage(0), "0.0%");
        assert_eq!(percentage(1), "0.1%");
        assert_eq!(percentage(333), "33.3%");
        assert_eq!(percentage(1000), "100.0%");
    }
}
