// Every picture, including a seek backwards, uses the same clock.
import { attr, button, element, failure, icon, iconButton, mark, request, svg, text, visible, words } from './app.js'

const signs = {
  play: 'M7 4L20 12 7 20Z',
  pause: 'M8 5v14M16 5v14',
  again: 'M4 4v6h6M4 10a8 8 0 1 1 1 7',
  Volume: 'M5 7a7 2.6 0 1 0 14 0 7 2.6 0 1 0-14 0M5 7v10a7 2.6 0 0 0 14 0V7M5 12a7 2.6 0 0 0 14 0',
  Computer: 'M3 4h18v13H3zM12 17v4M8 21h8',
  Service: 'M4 4h16v7H4zM4 13h16v7H4zM7 7h1M7 16h1',
  Network: 'M9 3h6v5H9zM12 8v4M6 16v-4h12v4M3 16h6v5H3zM15 16h6v5h-6z',
  Pool: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  Clock: 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M12 6v6l4 2',
  Internet: 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M3 12h18M12 3Q4 12 12 21Q20 12 12 3',
  Container: 'M3 7l9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5M12 12v10',
}

function sign(name, size = 16) {
  if (name === 'Folder' || name === 'Terminal') return icon(name === 'Folder' ? 'folder' : 'prompt', size)
  const node = svg('svg', { viewBox: '0 0 24 24', width: size, height: size, 'aria-hidden': true })
  node.append(svg('path', { d: signs[name] ?? signs.Service, 'stroke-width': 1.6 }))
  return node
}

function table(rows) {
  const list = element('table', 'demo-table')
  list.dir = 'ltr'
  for (const [i, cells] of rows.slice(0, 5).entries()) {
    const row = element('tr')
    for (const cell of cells.slice(0, 5)) row.append(element(i ? 'td' : 'th', '', cell))
    list.append(row)
  }
  return list
}

function stage(scene, before) {
  const node = element('div', 'demo-scene')
  const { things, links } = scene
  if (scene.table.length) {
    node.append(table(scene.table))
    return { node }
  }
  const boxes = things.map(thing => {
    const box = element('span', 'demo-box')
    if (thing.logo) mark(box, { logo: thing.logo, on: thing.state !== 'Off' }, 26)
    else box.append(sign(thing.kind, 26))
    const item = element('div', 'demo-thing', box, element('b', '', thing.name), element('small', '', thing.note))
    item.dataset.state = thing.state
    node.append(item)
    return item
  })
  const lines = links.map(link => {
    const wire = element('span', 'demo-link')
    wire.dataset.state = link.state
    if (link.state === 'Flow') wire.append(element('i'))
    node.prepend(wire)
    return wire
  })
  const previous = things.map(t => before?.things.findIndex(other => other.key === t.key) ?? -1)
  function layout() {
    const width = node.clientWidth
    const center = (index, count) => width / 2 + (index - (count - 1) / 2) * Math.min(220, width / count)
    const points = things.map((_, i) => center(i, things.length))
    boxes.forEach((box, i) => {
      box.style.left = points[i] + 'px'
      box.style.width = Math.min(190, width / things.length) + 'px'
      box.travel = previous[i] < 0 ? 0 : center(previous[i], before.things.length) - points[i]
    })
    lines.forEach((wire, i) => {
      const { from, to } = links[i]
      wire.style.left = Math.min(points[from], points[to]) + 35 + 'px'
      wire.style.width = Math.max(Math.abs(points[to] - points[from]) - 70, 0) + 'px'
      wire.style.transformOrigin = points[from] > points[to] ? 'right' : 'left'
    })
  }
  function draw(elapsed) {
    const progress = before ? ease(elapsed / .6) : 1
    boxes.forEach((box, i) => {
      const state = things[i].state
      box.style.transform = 'translateX(calc(-50% + ' + (box.travel || 0) * (1 - progress) + 'px))'
      box.style.opacity = state === 'Gone' ? 1 - progress * .85 : state === 'New' ? progress : 1
    })
    lines.forEach((wire, i) => {
      const { state } = links[i]
      wire.style.transform = 'scaleX(' + (state === 'Cut' ? 1 - progress : progress) + ')'
      if (wire.firstChild) wire.firstChild.style.transform = 'translateX(' + (elapsed % 1) * wire.clientWidth + 'px)'
    })
  }
  return { node, layout, draw }
}

function ease(t) {
  return 1 - (1 - Math.max(0, Math.min(1, t))) ** 3
}

function demoField(field) {
  const label = element('span', '', field.label)
  const line = element('div', 'demo-input')
  const node = element('div', 'demo-field', label, line)
  const typing = ['text', 'search'].includes(field.control)
  const letters = typing ? Array.from(new Intl.Segmenter().segment(field.value), part => part.segment) : []
  const buttons = field.choices.map((title, i) => {
    const chip = element('span', 'demo-chip', title)
    if (field.selected === i && field.logo) mark(chip, { logo: field.logo, on: true }, 14)
    if (field.selected === i || i < 3) line.append(chip)
    return chip
  })
  const target = buttons[field.selected] ?? line
  if (!buttons.length) line.classList.add('demo-text')
  function draw(elapsed) {
    const entered = elapsed - .35
    if (buttons.length) target.classList.toggle('chosen', entered >= 0)
    else {
      const count = Math.floor(Math.max(18, letters.length / .9) * entered)
      text(line, entered < 0 ? '' : typing ? letters.slice(0, count).join('') : field.value)
    }
  }
  return { node, target, draw }
}

function form(steps) {
  const fields = steps.filter(step => step.field).map(step => ({ ...demoField(step.field), from: step.from }))
  const go = element('span', 'demo-run', words.RUN)
  const pointer = svg('svg', { class: 'demo-pointer', viewBox: '0 0 12 16', width: 18, height: 24 })
  pointer.append(svg('path', { d: 'M1 1v11l3-2.5 2 4.5 2-1-2-4.3h4Z' }))
  const node = element('div', 'demo-form', ...fields.map(field => field.node), go, pointer)
  let points
  function layout() {
    const area = node.getBoundingClientRect()
    points = [{ x: area.width * .84, y: area.height - 12 }]
    for (const target of [...fields.map(field => field.target), go]) {
      const rect = target.getBoundingClientRect()
      points.push({ x: rect.left - area.left + rect.width / 2, y: rect.top - area.top + rect.height / 2 })
    }
  }
  function draw(seconds, step, runAt) {
    for (const field of fields) field.draw(seconds - field.from)
    const index = step.field ? fields.findIndex(f => f.from === step.from) : fields.length
    const elapsed = seconds - (step.field ? step.from : runAt - .5)
    const progress = ease(elapsed / .35)
    const down = elapsed >= .35 && elapsed < .5
    const from = points[index], to = points[index + 1]
    const x = from.x + (to.x - from.x) * progress
    const y = from.y + (to.y - from.y) * progress
    pointer.style.transform = 'translate(' + x + 'px,' + y + 'px) scale(' + (down ? .84 : 1) + ')'
    go.style.transform = down && !step.field ? 'scale(.94)' : ''
  }
  return { node, layout, draw }
}

function terminal(step) {
  const answer = element('div')
  const node = element('div', 'demo-terminal', element('div', '', '$ ' + step.line), answer)
  node.dir = 'ltr'
  return {
    node,
    draw(elapsed) {
      const count = Math.floor(Math.min(elapsed / 1.28, 1) * step.out.length)
      text(answer, step.out.slice(0, count).join('\n'))
    },
  }
}

function pictures(steps) {
  const node = element('div', 'demo-pictures')
  attr(node, 'aria-hidden', true)
  const inputs = form(steps)
  const stages = steps.map((step, i) => {
    if (step.scene) return stage(step.scene, i ? steps[0].scene : null)
    if (step.line) return terminal(step)
    return inputs
  })
  let current, last
  function draw(seconds) {
    last = seconds
    const index = steps.findLastIndex(step => step.from <= seconds)
    const step = steps[index]
    const runAt = step.end - 1.6
    const picture = step.line && seconds < runAt ? inputs : stages[index]
    if (current !== picture) {
      node.replaceChildren(picture.node)
      current = picture
      current.layout?.()
    }
    if (current === inputs) inputs.draw(seconds, step, runAt)
    else current.draw?.(seconds - (step.line ? runAt : step.from))
    return index
  }
  const observer = new ResizeObserver(() => {
    if (!current) return
    current.layout?.()
    draw(last)
  })
  observer.observe(node)
  return { node, draw, dispose() { observer.disconnect() } }
}

function clock(seconds) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0')
}

export function demonstration(path, head) {
  const node = element('section', 'demo')
  node.hidden = true
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  const events = new AbortController()
  const { signal } = events
  let frame, previous, elapsed = 0, playing = false, touched = false, seen = false
  let data, picture, curtain, bar, toggle, timeline, progress, caption, time, back, next, position = 0

  function pause() {
    touched = true
    cancelAnimationFrame(frame)
    playing = false
    if (toggle) updateButton()
  }

  function updateButton() {
    const again = elapsed >= data.length
    const label = words.text[playing ? 'film.pause' : again ? 'scene.card.again' : 'film.play']
    toggle.replaceChildren(sign(playing ? 'pause' : again ? 'again' : 'play', 14))
    toggle.title = label
    attr(toggle, 'aria-label', label)
  }

  function draw(seconds) {
    elapsed = Math.max(0, Math.min(seconds, data.length))
    position = picture.draw(elapsed)
    text(caption, data.steps[position].caption)
    progress.style.transform = 'scaleX(' + elapsed / data.length + ')'
    timeline.value = elapsed
    text(time, clock(Math.round(elapsed)) + ' / ' + clock(Math.round(data.length)))
    back.disabled = position === 0
    next.disabled = position === data.steps.length - 1
    if (!seen && (elapsed >= data.length || reduced.matches && next.disabled)) {
      seen = true
      request('film', { path, played: true }).catch(() => { seen = false })
    }
  }

  function tick(now) {
    if (!playing || !node.isConnected || document.hidden) return pause()
    const delta = previous === null ? 0 : (now - previous) / 1000
    previous = now
    draw(elapsed + (delta > 0 && delta <= .5 ? delta : 0))
    if (elapsed >= data.length) return pause()
    frame = requestAnimationFrame(tick)
  }

  function play() {
    if (reduced.matches || document.hidden || !node.isConnected) return
    if (playing) return pause()
    if (elapsed >= data.length) draw(0)
    playing = true
    previous = null
    updateButton()
    frame = requestAnimationFrame(tick)
  }

  function still(index) {
    draw(data.steps[index].end - .001)
  }

  function display(expanded) {
    pause()
    visible(curtain, !expanded)
    visible(node, expanded)
    visible(picture.node, expanded)
    visible(caption, expanded)
    visible(bar, expanded)
    node.classList.toggle('expanded', expanded)
    if (!expanded) return
    visible(toggle, !reduced.matches)
    visible(timeline.parentNode, !reduced.matches)
    visible(time, !reduced.matches)
    visible(back, reduced.matches)
    visible(next, reduced.matches)
    if (reduced.matches) still(position)
    else draw(elapsed)
  }

  async function load() {
    try {
      const answer = await request('film', { path })
      if (signal.aborted) return
      data = answer
      const label = words.text['scene.card.usage']
      attr(node, 'aria-label', label)
      picture = pictures(data.steps)
      const steps = element('ol', 'demo-steps', ...data.steps.map(step => element('li', '', step.caption)))
      const save = folded => request('film', { path, folded }).catch(() => failure(words.TRY_AGAIN))
      curtain = button(sign('play', 15), () => {
        save(false)
        display(true)
        play()
        ;(reduced.matches ? next : toggle).focus({ preventScroll: true })
      }, 'icon film-open')
      curtain.title = label + ' · ' + data.duration
      attr(curtain, 'aria-label', curtain.title)
      head.append(curtain)
      caption = element('p', 'demo-caption')
      attr(caption, 'aria-hidden', true)
      toggle = button(sign('play'), play, 'icon')
      timeline = element('input')
      timeline.type = 'range'
      timeline.min = 0
      timeline.max = data.length
      timeline.step = 'any'
      attr(timeline, 'aria-label', words.text['film.seek'])
      timeline.addEventListener('input', () => {
        draw(timeline.valueAsNumber)
        pause()
      })
      progress = element('i')
      time = element('span')
      back = iconButton('left', words.BACK, () => still(position - 1))
      next = iconButton('right', words.NEXT, () => still(position + 1))
      const fold = iconButton('close', words.text['scene.card.fold'], () => {
        save(true)
        display(false)
        curtain.focus({ preventScroll: true })
      })
      bar = element('div', 'demo-controls', back, next, toggle,
        element('div', 'demo-track', progress, timeline), time, fold)
      node.replaceChildren(picture.node, caption, bar, steps)
      const start = data.autoplay && !touched && !document.hidden
      display(data.open)
      if (start) play()
      reduced.addEventListener('change', () => display(curtain.hidden), { signal })
    } catch (error) {
      if (!signal.aborted) {
        node.hidden = false
        node.replaceChildren(button(words.TRY_AGAIN, load, 'button'))
      }
    }
  }

  document.addEventListener('visibilitychange', () => { if (document.hidden) pause() }, { signal })
  window.addEventListener('pagehide', pause, { signal })
  document.addEventListener('beforeinput', pause, { signal, capture: true })
  load()
  return {
    node, pause,
    dispose() {
      pause()
      events.abort()
      curtain?.remove()
      picture?.dispose()
    },
  }
}
