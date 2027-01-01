//! Aspect-driven adaptive photo wall, adapted from the justified-row and
//! harmonic-rhythm ideas in gallerySTUDIO (Apache-2.0, fixed at ec64f0ae).

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) index: usize,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    /// Uniform shrink applied to the requested field so the complete ragged
    /// stack fits its height. Frame chrome scales with this same factor, which
    /// keeps the original clear gutter between framed artworks intact.
    pub(super) fit: f32,
}

pub(super) const PAGE_LIMIT: usize = 15;
/// At or below this width/height ratio a photograph is a long vertical strip
/// rather than an ordinary phone portrait. Such a strip may never share a
/// column with another photograph.
pub(super) const LONG_PORTRAIT_MAX_ASPECT: f32 = 0.5;
/// Landscape photographs wider than this use horizontal-row packing by
/// default. A landscape-heavy page may additionally compete as staggered
/// salon columns instead of being forced into those rows.
const HORIZONTAL_MIN_ASPECT: f32 = 1.15;
const LANDSCAPE_SALON_MIN_ITEMS: usize = 6;
const LANDSCAPE_SALON_MAX_COLUMNS: usize = 6;

pub(super) fn page_count(total: usize) -> usize {
    total.div_ceil(PAGE_LIMIT).max(1)
}

/// Balanced page sizes: 30 → 15+15, 20 → 10+10, never a tiny orphan last page.
pub(super) fn page_range(total: usize, page: usize) -> (usize, usize) {
    let pages = page_count(total);
    let page = page.min(pages - 1);
    let base = total / pages;
    let extra = total % pages;
    let start = page * base + page.min(extra);
    let size = base + usize::from(page < extra);
    (start, size)
}

/// Stable Fisher–Yates order: opening, resizing and repainting never reshuffle.
pub(super) fn stable_order(count: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let mut state = seed ^ 0x9e3779b97f4a7c15;
    for i in (1..count).rev() {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let j = ((state.wrapping_mul(0x2545f4914f6cdd1d)) >> 32) as usize % (i + 1);
        order.swap(i, j);
    }
    order
}

/// Unequal-width salon columns. Width comes from the column, height is always
/// width / native aspect; columns have different totals and are centred
/// independently, producing a ragged top and bottom instead of a rectangle.
pub(super) fn plan(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
) -> Vec<Placement> {
    if aspects.is_empty() || order.len() != aspects.len() || field_width <= 0.0 {
        return Vec::new();
    }
    // Every geometry feeds the same candidate pool; no page type returns
    // early. Ordinary staggered columns preserve the salon wall, landscape-
    // heavy pages add the horizontal-stack variant, anchored wings preserve
    // long-strip interleaving, and balanced rows remain the fallback. The
    // shared wall-utilisation and readability score decides between them.
    let mut candidates: Vec<AdaptivePlan> = (1..=aspects.len())
        .filter_map(|count| {
            staggered_columns_plan(aspects, order, field_width, gap, field_height, count)
        })
        .collect();
    candidates.extend(landscape_column_plans(
        aspects,
        order,
        field_width,
        gap,
        field_height,
    ));
    candidates.extend(wing_column_plans(
        aspects,
        order,
        field_width,
        gap,
        field_height,
    ));
    if let Some(rows) = best_rows_plan(aspects, order, field_width, gap, field_height) {
        candidates.push(rows);
    }
    // A general legibility floor: keep a full-width candidate only when its
    // smallest artwork is still readable; if no candidate reaches it (for
    // example a page dominated by extremely long strips), rank all candidates
    // normally rather than dropping the page.
    let minimum_readable = 60.0 * (field_width / 900.0).max(0.0);
    if candidates
        .iter()
        .any(|candidate| candidate.min_width >= minimum_readable)
    {
        candidates.retain(|candidate| candidate.min_width >= minimum_readable);
    }
    candidates
        .into_iter()
        .max_by(|left, right| {
            plan_score(left, field_width).total_cmp(&plan_score(right, field_width))
        })
        .map_or_else(Vec::new, |plan| plan.placements)
}

fn plan_score(plan: &AdaptivePlan, field_width: f32) -> f32 {
    if plan.placements.is_empty() {
        return f32::NEG_INFINITY;
    }
    let min_x = plan
        .placements
        .iter()
        .map(|placement| placement.x)
        .fold(f32::INFINITY, f32::min);
    let max_x = plan
        .placements
        .iter()
        .map(|placement| placement.x + placement.width)
        .fold(f32::NEG_INFINITY, f32::max);
    let fill = ((max_x - min_x) / field_width.max(1.0)).clamp(0.0, 1.0);
    plan.min_width.max(0.0) * (0.15 + 0.85 * fill * fill) * (1.0 + 0.30 * plan.interleave)
}

const STAGGER_HEIGHT_PROFILE: [f32; 5] = [1.0, 0.94, 0.90, 0.97, 0.92];

fn staggered_alignment(column: usize) -> WingAlignment {
    match column % 4 {
        0 => WingAlignment::Top,
        2 => WingAlignment::Bottom,
        _ => WingAlignment::Center,
    }
}

/// Content-aware, full-width staggered columns. The column's contents decide
/// its inverse-aspect sum; a deliberately uneven height profile keeps the
/// salon rhythm (top / centre / bottom columns of different heights) while
/// solving widths so the column widths and gutters exactly fill the wall.
fn staggered_columns_plan(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
    columns: usize,
) -> Option<AdaptivePlan> {
    let columns = columns.clamp(1, aspects.len());
    let mut stacks: Vec<Vec<usize>> = vec![Vec::new(); columns];
    let mut inverse_load = vec![0.0_f32; columns];
    for &index in order {
        let inverse = 1.0 / aspects[index].clamp(0.2, 5.0);
        let chosen = (0..columns)
            .min_by(|&a, &b| {
                let left = (inverse_load[a] + inverse) / STAGGER_HEIGHT_PROFILE[a % 5];
                let right = (inverse_load[b] + inverse) / STAGGER_HEIGHT_PROFILE[b % 5];
                left.total_cmp(&right)
            })
            .unwrap_or(0);
        stacks[chosen].push(index);
        inverse_load[chosen] += inverse;
    }
    let mut inverse_sums = vec![0.0_f32; columns];
    let mut internal_gaps = vec![0.0_f32; columns];
    for (column, stack) in stacks.iter().enumerate() {
        if stack.is_empty() {
            return None;
        }
        inverse_sums[column] = stack
            .iter()
            .map(|&index| 1.0 / aspects[index].clamp(0.2, 5.0))
            .sum();
        internal_gaps[column] = gap * stack.len().saturating_sub(1) as f32;
    }
    let profiles: Vec<f32> = (0..columns)
        .map(|column| STAGGER_HEIGHT_PROFILE[column % STAGGER_HEIGHT_PROFILE.len()])
        .collect();
    let numerator = field_width - gap * columns.saturating_sub(1) as f32
        + (0..columns)
            .map(|column| internal_gaps[column] / inverse_sums[column])
            .sum::<f32>();
    let denominator = (0..columns)
        .map(|column| profiles[column] / inverse_sums[column])
        .sum::<f32>();
    if !numerator.is_finite() || !denominator.is_finite() || denominator <= 0.0 {
        return None;
    }
    let scale = numerator / denominator;
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let heights: Vec<f32> = profiles.iter().map(|profile| scale * profile).collect();
    let widths: Vec<f32> = (0..columns)
        .map(|column| (heights[column] - internal_gaps[column]) / inverse_sums[column])
        .collect();
    if heights
        .iter()
        .any(|height| *height <= 1.0 || *height > field_height + 0.05)
        || widths.iter().any(|width| *width <= 1.0)
    {
        return None;
    }
    let mut placements = Vec::with_capacity(aspects.len());
    let mut x = 0.0_f32;
    let mut min_width = f32::INFINITY;
    for column in 0..columns {
        let width = widths[column];
        let height = heights[column];
        min_width = min_width.min(width);
        let mut y = match staggered_alignment(column) {
            WingAlignment::Top => 0.0,
            WingAlignment::Bottom => field_height - height,
            WingAlignment::Center => (field_height - height) * 0.5,
        };
        for &index in &stacks[column] {
            let artwork_height = width / aspects[index].clamp(0.2, 5.0);
            placements.push(Placement {
                index,
                x,
                y,
                width,
                height: artwork_height,
                fit: 1.0,
            });
            y += artwork_height + gap;
        }
        x += width + gap;
    }
    ((x - gap - field_width).abs() < 0.5).then_some(AdaptivePlan {
        placements,
        fit: 1.0,
        min_width,
        interleave: 0.0,
    })
}

/// A horizontal page needs its own salon candidate. Ordinary row packing
/// aligns every horizontal edge and is therefore chosen for many wide
/// photographs, even when a 3–6 column stagger can fill the same wall.
/// Rebuild those landscape photos as content-aware vertical stacks of
/// different widths, heights and top/centre/bottom anchors. Giving the
/// resulting silhouette its full rhythm weight lets it compete with rows
/// instead of being discarded merely because a rigid row makes one picture a
/// few percent wider. Small pages and pages without a landscape majority keep
/// the ordinary candidates, where rows already read more naturally.
fn landscape_column_plans(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
) -> Vec<AdaptivePlan> {
    if aspects.len() < LANDSCAPE_SALON_MIN_ITEMS {
        return Vec::new();
    }
    let horizontal = aspects
        .iter()
        .filter(|&&aspect| aspect.clamp(0.2, 5.0) >= HORIZONTAL_MIN_ASPECT)
        .count();
    if horizontal * 5 < aspects.len() * 4 {
        return Vec::new();
    }
    (3..=aspects.len().min(LANDSCAPE_SALON_MAX_COLUMNS))
        .filter_map(|columns| {
            staggered_columns_plan(aspects, order, field_width, gap, field_height, columns)
        })
        .map(|mut plan| {
            plan.interleave = 1.0;
            plan
        })
        .collect()
}

struct AdaptivePlan {
    placements: Vec<Placement>,
    fit: f32,
    min_width: f32,
    interleave: f32,
}

fn best_rows_plan(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
) -> Option<AdaptivePlan> {
    (1..=aspects.len().min(7))
        .filter_map(|row_count| {
            balanced_rows_plan(aspects, order, field_width, gap, field_height, row_count)
        })
        .max_by(|left, right| {
            left.min_width
                .total_cmp(&right.min_width)
                .then_with(|| right.fit.total_cmp(&left.fit))
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WingAlignment {
    Top,
    Bottom,
    Center,
}

struct WingColumn {
    alignment: WingAlignment,
    anchor: Option<usize>,
    fillers: Vec<usize>,
    items: Vec<usize>,
    weight: f32,
    width: f32,
    height: f32,
}

/// Balanced salon wings for pages mixing long vertical photographs with
/// regular portraits and landscapes. Long strips anchor symmetric left and
/// right wings and alternate top / bottom; horizontal photographs are packed
/// into the resulting short-side gaps. Vertical regulars live in one or more
/// centred conventional columns. Widths are solved from column contents so
/// the whole staggered wall fills the field instead of shrinking globally
/// when its tallest column is long.
fn wing_column_plans(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
) -> Vec<AdaptivePlan> {
    let longs: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&index| aspects[index].clamp(0.2, 5.0) <= LONG_PORTRAIT_MAX_ASPECT)
        .collect();
    let regulars: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&index| aspects[index].clamp(0.2, 5.0) > LONG_PORTRAIT_MAX_ASPECT)
        .collect();
    if longs.is_empty() || regulars.is_empty() {
        return Vec::new();
    }
    const LONG_COLUMN_WEIGHT: f32 = 1.0;
    const HORIZONTAL_FILL_PREFERENCE: f32 = 25.0;
    const REGULAR_WEIGHTS: [f32; 5] = [1.16, 0.86, 1.02, 1.24, 0.92];
    let horizontal: Vec<usize> = regulars
        .iter()
        .copied()
        .filter(|&index| aspects[index].clamp(0.2, 5.0) >= HORIZONTAL_MIN_ASPECT)
        .collect();
    let vertical_regulars: Vec<usize> = regulars
        .iter()
        .copied()
        .filter(|&index| aspects[index].clamp(0.2, 5.0) < HORIZONTAL_MIN_ASPECT)
        .collect();
    let left_count = longs.len().div_ceil(2);
    let mut candidates = Vec::new();

    for regular_columns in 1..=regulars.len() {
        let column_count = longs.len() + regular_columns;
        let usable = field_width - gap * column_count.saturating_sub(1) as f32;
        if usable <= 1.0 {
            continue;
        }
        let mut columns = Vec::with_capacity(column_count);
        let long_column = |position: usize, index: usize| WingColumn {
            alignment: if position.is_multiple_of(2) {
                WingAlignment::Top
            } else {
                WingAlignment::Bottom
            },
            anchor: Some(index),
            fillers: Vec::new(),
            items: Vec::new(),
            weight: LONG_COLUMN_WEIGHT,
            width: 0.0,
            height: 0.0,
        };
        for (position, &index) in longs.iter().enumerate().take(left_count) {
            columns.push(long_column(position, index));
        }
        for offset in 0..regular_columns {
            columns.push(WingColumn {
                alignment: WingAlignment::Center,
                anchor: None,
                fillers: Vec::new(),
                items: Vec::new(),
                weight: REGULAR_WEIGHTS[offset % REGULAR_WEIGHTS.len()],
                width: 0.0,
                height: 0.0,
            });
        }
        for (position, &index) in longs.iter().enumerate().skip(left_count) {
            columns.push(long_column(position, index));
        }
        let weight_sum: f32 = columns.iter().map(|column| column.weight).sum();
        for column in &mut columns {
            column.width = usable * column.weight / weight_sum;
            if let Some(anchor) = column.anchor {
                column.height = column.width / aspects[anchor].clamp(0.2, 5.0);
            }
        }

        let center_start = left_count;
        let center_end = left_count + regular_columns;
        for &index in &vertical_regulars {
            let mut chosen = center_start;
            for column in (center_start + 1)..center_end {
                let candidate = columns[column].height - columns[column].weight * 70.0;
                let current = columns[chosen].height - columns[chosen].weight * 70.0;
                if candidate < current {
                    chosen = column;
                }
            }
            let added = columns[chosen].width / aspects[index].clamp(0.2, 5.0);
            columns[chosen].height += added + gap;
            columns[chosen].items.push(index);
        }

        for &index in &horizontal {
            let mut chosen = 0usize;
            let mut best_score = f32::INFINITY;
            for (column_index, column) in columns.iter().enumerate() {
                let added = column.width / aspects[index].clamp(0.2, 5.0)
                    + if column.height > 0.01 { gap } else { 0.0 };
                let empty_center = column.anchor.is_none() && column.items.is_empty();
                let score = column.height
                    + added
                    + if column.alignment == WingAlignment::Center {
                        HORIZONTAL_FILL_PREFERENCE
                    } else {
                        0.0
                    }
                    - if empty_center { 10_000.0 } else { 0.0 };
                if score < best_score {
                    best_score = score;
                    chosen = column_index;
                }
            }
            let column = &mut columns[chosen];
            let added = column.width / aspects[index].clamp(0.2, 5.0)
                + if column.height > 0.01 { gap } else { 0.0 };
            column.height += added;
            if column.anchor.is_some() {
                column.fillers.push(index);
            } else {
                column.items.push(index);
            }
        }

        let mut inverse_sums = vec![0.0_f32; column_count];
        let mut internal_gaps = vec![0.0_f32; column_count];
        let mut contents: Vec<Vec<usize>> = Vec::with_capacity(column_count);
        for (column_index, column) in columns.iter().enumerate() {
            let mut indices = Vec::new();
            if let Some(anchor) = column.anchor {
                if column.alignment == WingAlignment::Bottom {
                    indices.extend_from_slice(&column.fillers);
                    indices.push(anchor);
                } else {
                    indices.push(anchor);
                    indices.extend_from_slice(&column.fillers);
                }
            } else {
                indices.extend_from_slice(&column.items);
            }
            if indices.is_empty() {
                contents.clear();
                break;
            }
            inverse_sums[column_index] = indices
                .iter()
                .map(|&index| 1.0 / aspects[index].clamp(0.2, 5.0))
                .sum();
            internal_gaps[column_index] = gap * indices.len().saturating_sub(1) as f32;
            contents.push(indices);
        }
        if contents.len() != column_count {
            continue;
        }

        let mut center_index = 0usize;
        let profiles: Vec<f32> = columns
            .iter()
            .map(|column| match column.alignment {
                WingAlignment::Top => 1.0,
                WingAlignment::Bottom => 0.84,
                WingAlignment::Center => {
                    let profile = if center_index.is_multiple_of(2) {
                        0.94
                    } else {
                        0.84
                    };
                    center_index += 1;
                    profile
                }
            })
            .collect();
        let numerator = field_width - gap * column_count.saturating_sub(1) as f32
            + (0..column_count)
                .map(|column| internal_gaps[column] / inverse_sums[column])
                .sum::<f32>();
        let denominator = (0..column_count)
            .map(|column| profiles[column] / inverse_sums[column])
            .sum::<f32>();
        if !numerator.is_finite() || !denominator.is_finite() || denominator <= 0.0 {
            continue;
        }
        let scale = numerator / denominator;
        if !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let heights: Vec<f32> = profiles.iter().map(|profile| scale * profile).collect();
        let widths: Vec<f32> = (0..column_count)
            .map(|column| (heights[column] - internal_gaps[column]) / inverse_sums[column])
            .collect();
        if heights
            .iter()
            .any(|height| *height <= 1.0 || *height > field_height + 0.05)
            || widths.iter().any(|width| *width <= 1.0)
        {
            continue;
        }

        let mut x = 0.0_f32;
        let mut placements = Vec::with_capacity(aspects.len());
        let mut min_width = f32::INFINITY;
        let mut filled_anchor_columns = 0usize;
        for column_index in 0..column_count {
            let width = widths[column_index];
            let height = heights[column_index];
            min_width = min_width.min(width);
            let column = &columns[column_index];
            let ordered = contents[column_index].clone();
            let mut y = match column.alignment {
                WingAlignment::Top => 0.0,
                WingAlignment::Bottom => field_height - height,
                WingAlignment::Center => (field_height - height) * 0.5,
            };
            for index in ordered {
                let artwork_height = width / aspects[index].clamp(0.2, 5.0);
                placements.push(Placement {
                    index,
                    x,
                    y,
                    width,
                    height: artwork_height,
                    fit: 1.0,
                });
                y += artwork_height + gap;
            }
            if column.anchor.is_some() && !column.fillers.is_empty() {
                filled_anchor_columns += 1;
            }
            x += width + gap;
        }
        if (x - gap - field_width).abs() >= 0.5 {
            continue;
        }
        let filler_share = filled_anchor_columns as f32 / longs.len() as f32;
        candidates.push(AdaptivePlan {
            placements,
            fit: 1.0,
            min_width,
            // A dedicated alternating anchor column is already a salon
            // structure; horizontal fillers make it stronger.
            interleave: 0.6 + 0.4 * filler_share,
        });
    }
    candidates
}
/// Alternative gallery hanging for pages whose tallest masonry column would
/// force excessive global shrinking. Items are distributed over a small
/// number of optically balanced rows. Within each row the photos share one
/// height and together fill the original field width, so every aspect ratio is
/// preserved. A final uniform fit centres the complete rows vertically.
fn balanced_rows_plan(
    aspects: &[f32],
    order: &[usize],
    field_width: f32,
    gap: f32,
    field_height: f32,
    row_count: usize,
) -> Option<AdaptivePlan> {
    let count = aspects.len();
    let row_count = row_count.clamp(1, count);
    let base = count / row_count;
    let extra = count % row_count;
    let mut rows = Vec::with_capacity(row_count);
    let mut cursor = 0usize;
    let mut total_unscaled_height = 0.0f32;
    for row in 0..row_count {
        let row_len = base + usize::from(row < extra);
        let row_order = &order[cursor..cursor + row_len];
        cursor += row_len;
        let available = field_width - gap * (row_len.saturating_sub(1)) as f32;
        let aspect_sum: f32 = row_order
            .iter()
            .map(|&index| aspects[index].clamp(0.2, 5.0))
            .sum();
        if available <= 1.0 || aspect_sum <= 0.0 {
            return None;
        }
        let row_height = available / aspect_sum;
        total_unscaled_height += row_height;
        rows.push((row_order, row_height));
    }
    total_unscaled_height += gap * row_count.saturating_sub(1) as f32;
    if !total_unscaled_height.is_finite() || total_unscaled_height <= 1.0 {
        return None;
    }
    let fit = (field_height / total_unscaled_height).min(1.0);
    if fit <= 0.0 || !fit.is_finite() {
        return None;
    }
    let total_height = total_unscaled_height * fit;
    let scaled_row_width = field_width * fit;
    let left = (field_width - scaled_row_width) * 0.5;
    let mut y = (field_height - total_height) * 0.5;
    let mut placements = Vec::with_capacity(count);
    let mut min_width = f32::INFINITY;
    for (row_order, row_height) in rows {
        let height = row_height * fit;
        let mut x = left;
        for &index in row_order {
            let width = row_height * aspects[index].clamp(0.2, 5.0) * fit;
            placements.push(Placement {
                index,
                x,
                y,
                width,
                height,
                fit,
            });
            min_width = min_width.min(width);
            x += width + gap * fit;
        }
        y += height + gap * fit;
    }
    Some(AdaptivePlan {
        placements,
        fit,
        min_width,
        interleave: 0.0,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_preserve_each_aspect_and_one_uniform_gutter() {
        let aspects = [1.5, 1.5, 0.784, 1.5, 1.5, 1.5, 0.67, 1.5, 2.0, 1.33];
        let order = stable_order(aspects.len(), 77);
        let gap = 8.0;
        let plan = plan(&aspects, &order, 680.0, gap, 520.0);
        assert_eq!(plan.len(), aspects.len());
        for p in &plan {
            assert!((p.width / p.height - aspects[p.index]).abs() < 0.001);
            assert!(p.x >= -0.01 && p.x + p.width <= 680.01);
        }
        for (i, a) in plan.iter().enumerate() {
            for b in plan.iter().skip(i + 1) {
                let horizontal = a.x + a.width <= b.x + 0.01 || b.x + b.width <= a.x + 0.01;
                let vertical = a.y + a.height <= b.y + 0.01 || b.y + b.height <= a.y + 0.01;
                assert!(horizontal || vertical);
                if (a.y - b.y).abs() < 0.01 && (a.height - b.height).abs() < 0.01 {
                    let (left, right) = if a.x < b.x { (a, b) } else { (b, a) };
                    let has_tile_between = plan
                        .iter()
                        .any(|c| (c.y - a.y).abs() < 0.01 && c.x > left.x && c.x < right.x);
                    if !has_tile_between {
                        assert!((right.x - (left.x + left.width) - gap).abs() < 0.01);
                    }
                }
            }
        }
        assert_eq!(stable_order(10, 42), stable_order(10, 42));
        assert_eq!(page_count(30), 2);
        assert_eq!(page_range(30, 0), (0, 15));
        assert_eq!(page_range(20, 1), (10, 10));
    }

    #[test]
    fn extreme_portrait_page_uses_balanced_rows_instead_of_hair_thin_columns() {
        let aspects = [0.3_f32; 15];
        let order: Vec<usize> = (0..aspects.len()).collect();
        // Framed gallery gutter at 1x UI scale: 12px clear wall + two 18px frames.
        let gap = 48.0;
        let plan = plan(&aspects, &order, 900.0, gap, 500.0);
        assert_eq!(plan.len(), 15);
        let fit = plan[0].fit;
        assert!(fit > 0.80, "extreme page stays readable, fit={fit}");
        assert!(plan.iter().all(|placement| placement.width > 60.0));
        let mut rows: Vec<i32> = plan.iter().map(|p| p.y.round() as i32).collect();
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(
            rows.len(),
            2,
            "fifteen tall strips become two balanced rows"
        );
        let mut counts = [0usize; 2];
        for placement in &plan {
            let row = rows
                .iter()
                .position(|&y| y == placement.y.round() as i32)
                .unwrap();
            counts[row] += 1;
        }
        counts.sort_unstable();
        assert_eq!(counts, [7, 8]);
        for placement in &plan {
            assert!((placement.width / placement.height - aspects[placement.index]).abs() < 0.001);
        }
    }

    #[test]
    fn normal_portrait_page_keeps_the_original_ragged_masonry() {
        let aspects = [0.667_f32; 15];
        let order: Vec<usize> = (0..aspects.len()).collect();
        let plan = plan(&aspects, &order, 900.0, 48.0, 500.0);
        let ys: std::collections::BTreeSet<i32> = plan.iter().map(|p| p.y.round() as i32).collect();
        assert!(ys.len() > 2, "healthy pages keep the varied salon columns");
        assert_eq!(
            plan.iter().map(|p| p.fit).fold(f32::INFINITY, f32::min),
            plan[0].fit
        );
    }

    #[test]
    fn normal_portrait_page_uses_side_wall_instead_of_shrinking_five_columns() {
        let aspects = [0.667_f32; 15];
        let order: Vec<usize> = (0..aspects.len()).collect();
        let plan = plan(&aspects, &order, 900.0, 48.0, 500.0);
        let fit = plan[0].fit;
        assert!(
            fit > 0.95,
            "denser columns avoid a tiny scaled-down wall, fit={fit}"
        );
        let mut columns: Vec<i32> = plan.iter().map(|p| p.x.round() as i32).collect();
        columns.sort_unstable();
        columns.dedup();
        assert!(
            columns.len() >= 6,
            "ordinary portraits may use more than five columns"
        );
        let left = plan.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let right = plan
            .iter()
            .map(|p| p.x + p.width)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            right - left > 820.0,
            "gallery uses the available left/right wall"
        );
        assert!(plan.iter().all(|p| p.width > 70.0));
    }

    #[test]
    fn long_vertical_photos_own_dedicated_columns_beside_stacked_regulars() {
        // Two long strips and thirteen ordinary portraits: both long strips
        // must be alone in their own columns, while the regulars still stack.
        let mut aspects = vec![0.3_f32, 0.4];
        aspects.extend(std::iter::repeat_n(0.667_f32, 13));
        let order: Vec<usize> = (0..aspects.len()).collect();
        let plan = plan(&aspects, &order, 900.0, 48.0, 500.0);
        assert_eq!(plan.len(), 15);
        let fit = plan[0].fit;
        assert!(fit > 0.70, "hybrid page remains readable, fit={fit}");
        let long0 = plan.iter().find(|p| p.index == 0).unwrap();
        let long1 = plan.iter().find(|p| p.index == 1).unwrap();
        let long = [long0, long1];
        for candidate in long {
            for other in &plan {
                if std::ptr::eq(candidate, other) {
                    continue;
                }
                let separate = other.x >= candidate.x + candidate.width
                    || other.x + other.width <= candidate.x;
                assert!(separate, "long strip shares its column with another photo");
            }
        }
        assert!((long[0].x - long[1].x).abs() > 1.0);
        // At least one regular column contains several stacked photographs.
        let regular_xs: Vec<i32> = plan
            .iter()
            .filter(|p| p.index >= 2)
            .map(|p| p.x.round() as i32)
            .collect();
        let mut counts = std::collections::BTreeMap::new();
        for x in regular_xs {
            *counts.entry(x).or_insert(0usize) += 1;
        }
        assert!(counts.values().copied().max().unwrap_or(0) >= 2);
        for placement in &plan {
            assert!((placement.width / placement.height - aspects[placement.index]).abs() < 0.001);
        }
    }

    #[test]
    fn vertical_wings_alternate_up_and_down_while_horizontal_photos_fill_gaps() {
        // Five long strips, eight landscapes and two regular portraits.
        let mut aspects = vec![0.3_f32; 5];
        aspects.extend(std::iter::repeat_n(1.5_f32, 8));
        aspects.extend(std::iter::repeat_n(0.784_f32, 2));
        let order: Vec<usize> = (0..aspects.len()).collect();
        let gap = 48.0;
        let field_height = 500.0;
        let plan = plan(&aspects, &order, 900.0, gap, field_height);
        assert_eq!(plan.len(), 15);
        let fit = plan[0].fit;
        assert!(fit > 0.75, "wing collage stays large, fit={fit}");
        let anchors: Vec<&Placement> = (0..5)
            .map(|index| plan.iter().find(|p| p.index == index).unwrap())
            .collect();
        let mut xs: Vec<i32> = anchors.iter().map(|p| p.x.round() as i32).collect();
        xs.sort_unstable();
        xs.dedup();
        assert_eq!(xs.len(), 5, "each long strip has its own column");
        for (position, anchor) in anchors.iter().enumerate() {
            let mut fillers: Vec<&Placement> = plan
                .iter()
                .filter(|p| p.index >= 5 && p.index < 13 && (p.x - anchor.x).abs() < 0.01)
                .collect();
            fillers.sort_by(|a, b| a.y.total_cmp(&b.y));
            assert!(
                !fillers.is_empty(),
                "horizontal filler occupies the wing gap"
            );
            if position.is_multiple_of(2) {
                assert!(anchor.y.abs() < 0.01, "even anchor hangs from the top");
                let first = fillers[0];
                assert!(first.y >= anchor.y + anchor.height + gap * fit - 0.01);
            } else {
                assert!(
                    (anchor.y + anchor.height - field_height).abs() < 0.01,
                    "odd anchor seats at the bottom"
                );
                let last = fillers.last().unwrap();
                assert!(last.y + last.height + gap * fit <= anchor.y + 0.01);
            }
        }
        // Horizontal fillers retain landscape proportions; ordinary portraits
        // share the centred regular columns instead of invading a wing.
        for filler in plan.iter().filter(|p| (5..13).contains(&p.index)) {
            assert!((filler.width / filler.height - 1.5).abs() < 0.001);
        }
    }

    #[test]
    fn landscape_heavy_pages_use_staggered_salon_columns_instead_of_fixed_rows() {
        // These are the wide landscape ratios that previously made the common
        // score choose four rigid rows. The dedicated horizontal candidate
        // must keep the same full-width wall while producing real vertical
        // stacks with different anchors and independent column heights.
        let aspects = [
            2.40_f32, 2.28, 2.55, 2.18, 2.47, 2.33, 2.61, 2.20, 2.52, 2.39, 2.27, 2.44, 2.58, 2.21,
            2.36,
        ];
        let order = stable_order(aspects.len(), 0x4c41_4e44);
        let (field_width, gap, field_height) = (900.0_f32, 48.0_f32, 500.0_f32);
        let placements = plan(&aspects, &order, field_width, gap, field_height);

        assert_eq!(placements.len(), aspects.len());
        let min_x = placements.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let max_x = placements
            .iter()
            .map(|p| p.x + p.width)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = placements.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let max_y = placements
            .iter()
            .map(|p| p.y + p.height)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_width = placements
            .iter()
            .map(|p| p.width)
            .fold(f32::INFINITY, f32::min);
        assert!(min_x.abs() < 0.01 && (max_x - field_width).abs() < 0.01);
        assert!(min_y >= -0.01 && max_y <= field_height + 0.01);
        assert!(
            min_width >= 140.0,
            "wide salon columns became too thin: {min_width}"
        );
        assert!(placements.iter().all(|p| p.fit > 0.999));

        let mut columns = std::collections::BTreeMap::new();
        let mut ys = Vec::new();
        for placement in &placements {
            *columns
                .entry((placement.x * 2.0).round() as i32)
                .or_insert(0usize) += 1;
            ys.push((placement.y * 2.0).round() as i32);
            assert!((placement.width / placement.height - aspects[placement.index]).abs() < 0.001);
        }
        ys.sort_unstable();
        ys.dedup();
        assert!(
            (3..=LANDSCAPE_SALON_MAX_COLUMNS).contains(&columns.len()),
            "expected 3–6 independent salon columns, got {}",
            columns.len()
        );
        assert!(columns.values().all(|&count| count >= 2));
        assert!(
            ys.len() >= 8,
            "landscape photos collapsed onto a few rigid baselines"
        );
        for (i, a) in placements.iter().enumerate() {
            for b in placements.iter().skip(i + 1) {
                let horizontal = a.x + a.width <= b.x + 0.01 || b.x + b.width <= a.x + 0.01;
                let vertical = a.y + a.height <= b.y + 0.01 || b.y + b.height <= a.y + 0.01;
                assert!(horizontal || vertical, "landscape salon overlaps");
            }
        }
    }

    #[test]
    fn real_album_pages_fill_the_wall_with_salon_rhythm() {
        // Aspect sequences of the 395-photo local album from the two pages
        // that exposed the old wing-column problem: page 3 was healthy,
        // page 11 left both side walls unused after the uniform fit shrink.
        let (field_width, gap, field_height) = (900.0_f32, 48.0_f32, 500.0_f32);
        let cases = [
            (
                2usize,
                vec![
                    0.667, 0.667, 1.5, 0.667, 0.667, 0.667, 0.667, 0.667, 1.5, 0.667, 0.667, 0.667,
                    0.667, 0.667, 0.667,
                ],
            ),
            (
                10usize,
                vec![
                    1.5, 0.667, 0.222, 0.649, 0.667, 1.499, 1.499, 1.499, 1.5, 0.667, 0.667, 0.333,
                    0.667, 0.667, 0.667,
                ],
            ),
        ];
        for (page, aspects) in cases {
            let seed = 1u64 ^ ((page as u64) << 32);
            let order = stable_order(aspects.len(), seed);
            let placements = plan(&aspects, &order, field_width, gap, field_height);
            assert_eq!(placements.len(), aspects.len());
            let min_x = placements.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
            let max_x = placements
                .iter()
                .map(|p| p.x + p.width)
                .fold(f32::NEG_INFINITY, f32::max);
            let min_y = placements.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
            let max_y = placements
                .iter()
                .map(|p| p.y + p.height)
                .fold(f32::NEG_INFINITY, f32::max);
            let min_width = placements
                .iter()
                .map(|p| p.width)
                .fold(f32::INFINITY, f32::min);
            assert!(
                max_x - min_x >= 899.0,
                "page {page} leaves side wall unused"
            );
            assert!(min_x >= -0.01 && max_x <= field_width + 0.01);
            assert!(min_y >= -0.01 && max_y <= field_height + 0.01);
            assert!(
                min_width >= 60.0,
                "page {page} has an unreadable column: {min_width}"
            );
            assert!(placements.iter().all(|p| p.fit > 0.999));
            let mut ys: Vec<i32> = placements.iter().map(|p| p.y.round() as i32).collect();
            ys.sort_unstable();
            ys.dedup();
            assert!(ys.len() >= 8, "page {page} collapsed into a rigid grid");
            for (i, a) in placements.iter().enumerate() {
                assert!((a.width / a.height - aspects[a.index]).abs() < 0.001);
                for b in placements.iter().skip(i + 1) {
                    let horizontal = a.x + a.width <= b.x + 0.01 || b.x + b.width <= a.x + 0.01;
                    let vertical = a.y + a.height <= b.y + 0.01 || b.y + b.height <= a.y + 0.01;
                    assert!(horizontal || vertical, "page {page} overlaps");
                }
            }
            if page == 10 {
                for aspect in [0.222_f32, 0.333] {
                    let index = aspects.iter().position(|&value| value == aspect).unwrap();
                    let anchor = placements.iter().find(|p| p.index == index).unwrap();
                    let column_count = placements
                        .iter()
                        .filter(|p| (p.x - anchor.x).abs() < 0.01)
                        .count();
                    assert_eq!(
                        column_count, 1,
                        "long strip {aspect} must anchor its own column"
                    );
                }
            }
        }
    }
}
