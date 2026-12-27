// Match the window even while a drag crosses the two different thresholds.
export function edge({ min, max, collapse, expand, page, window }) {
  function dragged(wish, x, width) {
    if (width < window) return wish
    if (x < collapse || (wish.narrow && x <= expand)) return { ...wish, narrow: true }
    return { width: Math.min(max, Math.max(min, Math.round(x))), narrow: false }
  }

  function shown(wish, width) {
    const room = Math.floor(width - page)
    if (wish.narrow || width < window || room < min) return { ...wish, narrow: true }
    return { width: Math.min(room, max, Math.max(min, wish.width)), narrow: false }
  }

  function step(wish, by) {
    if (wish.narrow) return { ...wish, narrow: by <= 0 }
    if (wish.width === min && by < 0) return { ...wish, narrow: true }
    return { width: Math.min(max, Math.max(min, wish.width + by)), narrow: false }
  }

  return { dragged, shown, step }
}
