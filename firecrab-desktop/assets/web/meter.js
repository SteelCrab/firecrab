import { attr, element, text } from './app.js'

export function meter() {
  const fill = element('i')
  const bar = element('span', 'download-meter', fill)
  attr(bar, 'role', 'progressbar')
  bar.update = line => {
    bar.hidden = line?.fraction == null
    if (bar.hidden) return
    const fraction = Math.max(0, Math.min(1, line.fraction))
    attr(bar, 'aria-label', line.text)
    attr(bar, 'aria-valuenow', Math.round(fraction * 100))
    fill.style.transform = 'scaleX(' + fraction + ')'
    bar.classList.toggle('working', Boolean(line.working))
  }
  return bar
}

export function showMeter(node, label, line) {
  if (!node.bar || node.lastChild !== node.bar) {
    node.label = element('span')
    node.bar = meter()
    node.replaceChildren(node.label, node.bar)
  }
  text(node.label, label)
  node.bar.update(line)
  node.title = label
}
