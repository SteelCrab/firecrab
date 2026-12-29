// The terminals of a sandbox: a strip of chips above the one in use. The server owns them and
// their emulator; this page paints rows of text and sends keys in order.
import { act, attr, button, element, enabled, failure, icon, iconButton, menuButton, request, rows, state, text, visible,
  words } from './app.js'
import { label } from './ai.js'
import { packets } from './screen.js'

const LINE = Math.round(13 * 1.35)
const LIMIT = 8
const CLICKS = 450

// ----- Keys -----

const PASTE = 1024 * 1024
const NAMES = new Set(['Enter', 'Tab', 'Backspace', 'Escape', 'ArrowUp', 'ArrowDown', 'ArrowLeft',
  'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown', 'Insert', 'Delete'])

// Windows keeps Ctrl+Shift+Esc for itself.
const leaveKey = mac => mac ? 'Ctrl+Shift+Esc' : 'Shift+F6'

// What a key does while the terminal has the focus: a key for the program, text for the field,
// or what the browser does with it.
function route(e, mac) {
  const leave = mac ? e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && e.key === 'Escape'
    : e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && e.key === 'F6'
  if (leave) return 'leave'
  if (e.isComposing || e.keyCode === 229) return 'text'
  return meaning(e, mac)
}

// The key itself, as if no composition went on.
function meaning(e, mac) {
  const mods = { shift: e.shiftKey, ctrl: e.ctrlKey, alt: e.altKey, meta: e.metaKey }
  const named = NAMES.has(e.key) || /^F([1-9]|1[0-2])$/.test(e.key)
  // The letter of the layout; the key position only where the layout has no Latin letters.
  const letter = /^[a-z]$/i.test(e.key) ? e.key.toLowerCase()
    : /^Key([A-Z])$/.exec(e.code)?.[1].toLowerCase() ?? /^Digit(\d)$/.exec(e.code)?.[1]
  if (e.metaKey) {
    if (mac && ['ArrowLeft', 'ArrowRight', 'Backspace'].includes(e.key)) return { type: 'key', name: e.key, ...mods }
    // ⌘V comes back as a paste; ⌘T, ⌘W and the rest stay with the browser.
    return mac && letter === 'c' && !e.shiftKey && !e.altKey && !e.ctrlKey ? 'copy' : 'browser'
  }
  if (!mac && e.ctrlKey && e.shiftKey && !e.altKey) {
    if (letter === 'c') return 'copy'
    if (['v', 't', 'w'].includes(letter)) return 'browser'
  }
  if (named) return { type: 'key', name: e.key, ...mods }
  if (Array.from(e.key).length !== 1) return ['Dead', 'Process', 'Unidentified'].includes(e.key) ? 'text' : 'browser'
  // Option types its character on a Mac, and AltGr everywhere.
  if (e.getModifierState?.('AltGraph') || !(e.ctrlKey || (e.altKey && !mac))) return 'text'
  return { type: 'key', char: letter ?? e.key, text: e.key, ...mods }
}

// The hidden field takes the keys, so that input methods and paste work. A finished
// composition goes out once, whatever order the browser gives its events in.
function keyboard(input, send, hooks, mac) {
  // `later` is a key pressed in a composition, sent at its key up if it ended the composition.
  // The leave key leaves at its key up in any case.
  // `ended` is true only between a finished composition and the next key.
  let composing = false, committed = null, later = null, ended = false
  const clear = () => { input.value = '' }
  // A key that ends a composition: a name other than Enter or Backspace, or with Ctrl or Alt.
  const ends = what => typeof what === 'object' &&
    (what.name ? !['Enter', 'Backspace'].includes(what.name) : what.ctrl || what.alt)
  input.addEventListener('compositionstart', () => {
    composing = true
    committed = null
    later = null
    hooks.preedit('')
    hooks.end()
  })
  input.addEventListener('compositionupdate', e => hooks.preedit(e.data ?? ''))
  input.addEventListener('compositionend', e => {
    if (composing && e.data) {
      send({ type: 'text', text: e.data })
      committed = e.data
      ended = true
      if (later) later.committed = true
    }
    composing = false
    hooks.preedit('')
    clear()
  })
  input.addEventListener('input', e => {
    if (e.isComposing || composing) return
    if (e.inputType === 'insertLineBreak' || e.inputType === 'insertParagraph') {
      send({ type: 'key', name: 'Enter', shift: false, ctrl: false, alt: false, meta: false })
    } else if (e.data && e.data !== committed && e.inputType !== 'insertFromPaste') {
      // Safari repeats a finished composition as typed text after its end.
      send({ type: 'text', text: e.data })
    }
    committed = null
    clear()
  })
  input.addEventListener('keydown', e => {
    const after = ended
    ended = false
    if (composing || e.isComposing) {
      const what = route(e, mac) === 'leave' ? 'leave' : meaning(e, mac)
      if (what === 'leave' || ends(what)) {
        later = { code: e.code, what, committed: false }
        e.stopPropagation()
      }
      if (composing) return
    } else {
      // The text of the last composition no longer counts as a repeat.
      committed = null
    }
    let what = route(e, mac)
    // Safari ends the composition first and then gives its key as one more of it.
    if (what === 'text' && after && !e.isComposing && ends(meaning(e, mac))) what = meaning(e, mac)
    if (what === 'text' || what === 'browser') return
    if (later?.code === e.code) later = null
    committed = null
    e.preventDefault()
    // Ctrl+K, Ctrl+B and Ctrl+J belong to the program here, not to the page.
    e.stopPropagation()
    if (what === 'leave') hooks.leave()
    else if (what === 'copy') hooks.copy()
    else send(what)
  })
  input.addEventListener('keyup', e => {
    if (later?.code !== e.code) return
    if (later.what === 'leave') hooks.leave()
    else if (later.committed) send(later.what)
    later = null
  })
  input.addEventListener('paste', e => {
    e.preventDefault()
    const value = e.clipboardData?.getData('text/plain')
    if (!value) return
    if (new TextEncoder().encode(value).length > PASTE) return hooks.tooLong()
    send({ type: 'paste', text: value })
  })
  input.addEventListener('copy', e => {
    const value = hooks.selection()
    if (!value) return
    e.preventDefault()
    e.clipboardData.setData('text/plain', value)
  })
  input.addEventListener('blur', () => {
    composing = false
    committed = null
    later = null
    ended = false
    hooks.preedit('')
    clear()
  })
}

// A terminal that opens late takes the keys only from the page itself, a tab or its own screen.
function mayFocus(active, body, node) {
  return !active || active === body || node.contains(active) || active.getAttribute('role') === 'tab'
}

// A click on a tab gives the keys to the terminal; the arrows on the tabs keep them there.
function tabFocus(active) {
  return active?.getAttribute('role') !== 'tab' || !active.matches(':focus-visible')
}

// The button of an empty tab. While the sandbox turns on, its line says so alone.
function emptyButton(vm) {
  if (vm.terminals?.waiting || vm.opening) return null
  return vm.running ? 'TERMINAL' : 'ON_AND_TERMINAL'
}

// ----- End of keys -----

// The requests of one page, one at a time and in order. A newer size, move or wheel
// joins the one that waits.
function sender(vm) {
  let pending = [], busy = false
  async function next() {
    if (busy || !pending.length) return
    busy = true
    const id = pending[0].id
    let n = 0
    while (n < pending.length && n < 64 && pending[n].id === id) {
      if (pending[n++].event.type === 'paste') break
    }
    const batch = pending.splice(0, n)
    const body = { vm, events: batch.map(item => item.event) }
    if (id != null) body.id = id
    let answer = null, failed = false
    try {
      answer = await request('terminal', body)
    } catch (error) {
      // A discarded Close needs the same result as the failed request ahead of it.
      failed = error.status !== 409
      for (const item of pending) if (item.id === id && item.done) batch.push(item)
      pending = pending.filter(item => item.id !== id)
    }
    busy = false
    for (const item of batch) item.done?.(answer, failed)
    if (failed) failure(label('screen.input_failed'))
    next()
  }
  return (id, event, done) => {
    const last = pending.at(-1)
    if (last && last.id === id && !last.done && last.event.type === event.type) {
      if (event.type === 'size' || (event.type === 'pointer' && event.motion && last.event.motion)) {
        last.event = event
        return
      }
      if (event.type === 'wheel' && Math.sign(event.lines) === Math.sign(last.event.lines)) {
        last.event = { ...event, lines: last.event.lines + event.lines }
        return
      }
    }
    pending.push({ id, event, done })
    next()
  }
}

// ----- Lines and blocks, drawn so that frames meet across cells -----

// The arms of U+2500–257F, as in the window: up, right, down, left. 1 light, 2 heavy, 3 double.
const ARMS = ('0101 0202 1010 2020 .... .... .... .... .... .... .... .... 0110 0210 0120 0220 ' +
  '0011 0012 0021 0022 1100 1200 2100 2200 1001 1002 2001 2002 1110 1210 2110 1120 ' +
  '2120 2210 1220 2220 1011 1012 2011 1021 2021 2012 1022 2022 0111 0112 0211 0212 ' +
  '0121 0122 0221 0222 1101 1102 1201 1202 2101 2102 2201 2202 1111 1112 1211 1212 ' +
  '2111 1121 2121 2112 2211 1122 1221 2212 1222 2122 2221 2222 .... .... .... .... ' +
  '0303 3030 0310 0130 0330 0013 0031 0033 1300 3100 3300 1003 3001 3003 1310 3130 ' +
  '3330 1013 3031 3033 0313 0131 0333 1303 3101 3303 1313 3131 3333 0110 0011 1001 ' +
  '1100 .... .... .... 0001 1000 0100 0010 0002 2000 0200 0020 0201 1020 0102 2010').split(' ')

function drawn(c) {
  const n = c.codePointAt(0)
  return n >= 0x2500 && n <= 0x259f && !(n >= 0x2571 && n <= 0x2573)
}

// The shape of `c` on a cell of w × h, as rectangles and a frame, like the window draws it.
function shape(c, w, h, scale) {
  const n = c.codePointAt(0)
  const px = v => Math.round(v * scale) / scale
  const light = Math.max(px(Math.max(w / 8, 1)), 1 / scale)
  const heavy = px(light * 2)
  const x = px(w / 2 - light / 2) + light / 2, y = px(h / 2 - light / 2) + light / 2
  const rects = []
  // A line that reaches an edge goes on under the next cell, so that no seam shows between them.
  const fill = (x0, y0, x1, y1, alpha = 1) => {
    if (n < 0x2580 && x0 <= 0) x0 = -EDGE
    if (n < 0x2580 && x1 >= w) x1 = w + EDGE
    if (x1 > x0 && y1 > y0) rects.push([x0, y0, x1 - x0, y1 - y0, alpha])
  }
  if (n >= 0x2580) {
    const mx = px(w / 2), my = px(h / 2), eighth = (k, of) => px(of * k / 8)
    if (n === 0x2580) fill(0, 0, w, my)
    else if (n <= 0x2588) fill(0, h - eighth(n - 0x2580, h), w, h)
    else if (n <= 0x258f) fill(0, 0, eighth(0x2590 - n, w), h)
    else if (n === 0x2590) fill(mx, 0, w, h)
    else if (n <= 0x2593) fill(0, 0, w, h, (n - 0x2590) / 4)
    else if (n === 0x2594) fill(0, 0, w, eighth(1, h))
    else if (n === 0x2595) fill(w - eighth(1, w), 0, w, h)
    else {
      const bits = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][n - 0x2596]
      const parts = [[0, 0, mx, my], [mx, 0, w, my], [0, my, mx, h], [mx, my, w, h]]
      parts.forEach((part, i) => { if (bits & (1 << i)) fill(...part) })
    }
    return { rects }
  }
  const dashes = (i, parts) => {
    const horizontal = i % 4 < 2, half = (i % 2 ? heavy : light) / 2
    const step = (horizontal ? w : h) / parts
    for (let k = 0; k < parts; k++) {
      const a = px(step * k + step / 4), b = px(step * (k + 1) - step / 4)
      if (horizontal) fill(a, y - half, b, y + half)
      else fill(x - half, a, x + half, b)
    }
  }
  if (n >= 0x2504 && n <= 0x250b) {
    dashes(n - 0x2504, n < 0x2508 ? 3 : 4)
    return { rects }
  }
  if (n >= 0x254c && n <= 0x254f) {
    dashes(n - 0x254c, 2)
    return { rects }
  }
  const [up, right, down, left] = Array.from(ARMS[n - 0x2500], Number)
  if (n >= 0x256d && n <= 0x2570) {
    // A quarter of a rounded frame two cells large, cut to this one.
    const r = Math.min(x, w - x, y, h - y)
    const fx = left && !right ? x - 2 * w : x, fy = up ? y - 2 * h : y
    return { rects, frame: [fx, fy, 2 * w, 2 * h, r], light }
  }
  const width = arm => arm === 2 ? heavy : arm ? light : 0
  const g = light, half = light / 2
  const across = (a, b, one) => a === 3 || b === 3 ? (a === 3 && b === 3 && one ? -g + half : g + half)
    : Math.max(width(a), width(b)) / 2
  const v = across(left, right, !up !== !down)
  const hh = across(up, down, !left !== !right)
  if (up === 1 || up === 2) fill(x - width(up) / 2, 0, x + width(up) / 2, y + v)
  if (down === 1 || down === 2) fill(x - width(down) / 2, y - v, x + width(down) / 2, h)
  if (left === 1 || left === 2) fill(0, y - width(left) / 2, x + hh, y + width(left) / 2)
  if (right === 1 || right === 2) fill(x - hh, y - width(right) / 2, w, y + width(right) / 2)
  // A double line stops at the double line across it on its side, or goes on to the far one.
  const reach = (near, a, b) => near === 3 && (a === 3 || b === 3) ? -g + half
    : a === 3 || b === 3 ? g + half : Math.max(width(a), width(b)) / 2
  for (const [arm, first] of [[up, true], [down, false]]) {
    if (arm !== 3) continue
    for (const [side, near] of [[-g, left], [g, right]]) {
      const r = reach(near, left, right)
      const [a, b] = first ? [0, y + r] : [y - r, h]
      fill(x + side - half, a, x + side + half, b)
    }
  }
  for (const [arm, first] of [[left, true], [right, false]]) {
    if (arm !== 3) continue
    for (const [side, near] of [[-g, up], [g, down]]) {
      const r = reach(near, up, down)
      const [a, b] = first ? [0, x + r] : [x - r, w]
      fill(a, y + side - half, b, y + side + half)
    }
  }
  return { rects }
}

const EDGE = 1
const masks = new Map()
function mask(c, w, h, scale) {
  const key = c + ' ' + w + ' ' + scale
  let url = masks.get(key)
  if (url) return url
  const { rects, frame, light } = shape(c, w, h, scale)
  const round = v => Math.round(v * 1000) / 1000
  let body = rects.map(([x, y, rw, rh, a]) => `<rect x='${round(x)}' y='${round(y)}' width='${round(rw)}' ` +
    `height='${round(rh)}'${a < 1 ? ` fill-opacity='${a}'` : ''}/>`).join('')
  if (frame) {
    const [x, y, fw, fh, r] = frame.map(round)
    body += `<rect x='${x}' y='${y}' width='${fw}' height='${fh}' rx='${r}' fill='none' stroke='black' stroke-width='${round(light)}'/>`
  }
  const width = round(w + 2 * EDGE)
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='${width}' height='${h}' viewBox='${-EDGE} 0 ${width} ${h}'>${body}</svg>`
  url = `url("data:image/svg+xml,${encodeURIComponent(svg)}")`
  masks.set(key, url)
  return url
}

// ----- The picture -----

const MARK = /\p{M}/u
const WIDE = /[\u1100-\u115f\u2e80-\u303e\u3041-\u33ff\u3400-\u4dbf\u4e00-\u9fff\ua000-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe4f\uff00-\uff60\uffe0-\uffe6]|[\u{1f300}-\u{1f64f}\u{1f900}-\u{1f9ff}\u{20000}-\u{3fffd}]/u

const hex = value => '#' + value.toString(16).padStart(6, '0')

// One row of the server as spans of text nodes. A character that is not plain ASCII sits in a
// box of its cells, so that another font cannot move the rest.
function paintRow(node, spans, styles, cell) {
  const parts = document.createDocumentFragment()
  for (const [, cells, content, index, wide] of spans) {
    const [fg, bg, flags] = styles[index] ?? [-1, -2, 0]
    const span = document.createElement('span')
    span.style.setProperty('--n', cells)
    if (fg >= 0) span.style.color = hex(fg)
    else if (fg === -2) span.classList.add('ground')
    if (bg >= 0) span.style.backgroundColor = hex(bg)
    else if (bg === -1) span.classList.add('inked')
    for (const [bit, name] of [[1, 'b'], [2, 'i'], [4, 'd'], [8, 'u'], [16, 's'], [32, 'sel']]) {
      if (flags & bit) span.classList.add(name)
    }
    if (wide) {
      span.append(element('b', 'w', content))
      parts.append(span)
      continue
    }
    let plain = ''
    const chars = Array.from(content)
    for (let i = 0; i < chars.length; i++) {
      let c = chars[i]
      const code = c.codePointAt(0)
      if (code >= 0x20 && code < 0x7f && !MARK.test(chars[i + 1] ?? '')) {
        plain += c
        continue
      }
      // Text before a box keeps its cells exactly, so that boxes of one column meet on every row.
      if (plain) {
        const run = element('b', 't', plain)
        run.style.setProperty('--n', plain.length)
        span.append(run)
      }
      plain = ''
      while (MARK.test(chars[i + 1] ?? '')) c += chars[++i]
      const box = element('b', '', c)
      if (drawn(c)) {
        box.className = 'shape'
        box.style.maskImage = box.style.webkitMaskImage = mask(c, cell.w, LINE, cell.scale)
      }
      span.append(box)
    }
    if (plain) span.append(plain)
    parts.append(span)
  }
  node.replaceChildren(parts)
}

function screenOf(input) {
  const rowsNode = element('div', 'term-rows')
  const cursor = element('div', 'term-cursor')
  const preedit = element('span', 'term-preedit')
  const hover = element('div', 'term-hover')
  const wait = element('p', 'term-wait')
  const probe = element('span', 'term-probe', '0'.repeat(10))
  const node = element('div', 'term-screen', probe, rowsNode, hover, cursor, preedit, wait, input)
  attr(probe, 'aria-hidden', true)
  visible(cursor, false)
  visible(preedit, false)
  visible(wait, false)
  let frame = null, cell = { w: 0, scale: 0 }, focused = false, composing = ''

  function measure() {
    const w = probe.getBoundingClientRect().width / 10 || 7.8
    const scale = devicePixelRatio || 1
    if (w === cell.w && scale === cell.scale) return false
    cell = { w, scale }
    node.style.setProperty('--cell', w + 'px')
    // A wide character fills its two cells: 15px for cells of 7.8px.
    node.style.setProperty('--wide', Math.floor(2 * w) + 'px')
    return true
  }
  function place(target, row, col, cells) {
    target.style.left = col * cell.w + 'px'
    target.style.top = row * LINE + 'px'
    if (cells != null) target.style.width = cells * cell.w + 'px'
  }
  function show() {
    const at = frame?.cursor
    // A hidden cursor keeps its place for the field and the text being composed.
    const [row, col, wide, shown = true] = at ?? [0, 0, false]
    visible(cursor, at && shown && !composing && wait.hidden)
    place(cursor, row, col, wide ? 2 : 1)
    cursor.classList.toggle('focused', focused)
    place(input, row, col)
    visible(preedit, composing && at)
    if (composing && at) {
      place(preedit, row, col)
      preedit.replaceChildren(...Array.from(composing, c => element('b', WIDE.test(c) ? 'w' : '', c)))
    }
  }
  function repaint() {
    frame?.rows.forEach((row, i) => { if (row) paintRow(rowsNode.children[i], row, frame.styles[i], cell) })
  }
  measure()
  return {
    node,
    get frame() { return frame },
    apply(data) {
      if (!frame || data.size) {
        const [count] = data.size ?? frame.size
        // A new size sends every row again, but only what changed of the rest.
        const { cursor = null, modes = {}, links = [], copy = null } = frame ?? {}
        frame = { size: data.size ?? frame.size, rows: [], styles: [], cursor, modes, links, copy }
        while (rowsNode.children.length > count) rowsNode.lastChild.remove()
        while (rowsNode.children.length < count) rowsNode.append(element('div', 'term-row'))
      }
      for (const [i, spans] of data.rows) {
        if (!rowsNode.children[i]) continue
        paintRow(rowsNode.children[i], spans, data.styles, cell)
        frame.rows[i] = spans
        frame.styles[i] = data.styles
      }
      for (const name of ['cursor', 'modes', 'links', 'copy']) {
        if (name in data) frame[name] = data[name]
      }
      show()
    },
    get blank() {
      return !frame || frame.rows.every(row => !row || row.every(span => !span[2].trim()))
    },
    reset() {
      frame = null
      rowsNode.replaceChildren()
      hover.replaceChildren()
      show()
    },
    // The size that fits, in cells.
    fit(width, height) {
      if (measure()) repaint()
      return {
        rows: Math.max(2, Math.min(500, Math.floor(height / LINE))),
        cols: Math.max(10, Math.min(1000, Math.floor(width / cell.w))),
      }
    },
    at(e) {
      const box = rowsNode.getBoundingClientRect()
      const [count, cols] = frame?.size ?? [1, 1]
      const x = Math.max(0, (e.clientX - box.left) / cell.w), y = Math.max(0, (e.clientY - box.top) / LINE)
      const col = Math.min(cols - 1, Math.floor(x))
      return { row: Math.min(count - 1, Math.floor(y)), col, right: x - col >= 0.5 }
    },
    link(point) {
      return frame?.links?.find(([row, start, end]) => row === point.row && point.col >= start && point.col < end)?.[3]
    },
    underline(url) {
      const marks = url ? frame.links.filter(link => link[3] === url) : []
      hover.replaceChildren(...marks.map(([row, start, end]) => {
        const line = element('i')
        place(line, row, start, end - start)
        return line
      }))
      node.classList.toggle('pointing', Boolean(url))
    },
    focus(on) {
      focused = on
      show()
    },
    preedit(value) {
      composing = value
      show()
    },
    waiting(line) {
      visible(wait, line)
      text(wait, line ?? '')
      show()
    },
  }
}

// ----- The page -----

// Only addresses of the web open, and the sign-in only at its own sites.
function safe(url, signIn = false) {
  try {
    const { protocol, hostname } = new URL(url)
    if (signIn) return protocol === 'https:' && /(^|\.)(claude\.ai|claude\.com|anthropic\.com)$/.test(hostname)
    return protocol === 'https:' || protocol === 'http:'
  } catch {
    return false
  }
}

// A long name loses its middle.
function chipName(name) {
  const letters = Array.from(name)
  const end = letters.splice(Math.max(0, letters.length - Math.min(10, Math.floor(letters.length / 3))))
  return [element('span', 'start', letters.join('')), element('span', 'end', end.join(''))]
}

const pages = new Set()

// "터미널 열기" anywhere on the page: the terminal page of that sandbox. A sign-in goes back
// to where the person was when it is done.
export function openTerminal(answer, signIn = false) {
  if (!answer?.vm) return
  for (const page of pages) page.open(answer, signIn)
}

export function addTab(title, run) {
  const plus = iconButton('plus', title, run)
  plus.classList.add('add-tab')
  return plus
}

export function emptyTerminal(openOutside, update) {
  let vm
  const emptyLine = element('p')
  const first = button('', (_, node) => {
    if (openOutside && !state.terminalsHere) return state.terminalUpdate ? update() : openOutside(node)
    return act('terminal', { vm: vm.id }, node)
  }, 'button strong')
  const more = menuButton(false, () => [
    { id: 'window', label: words.text['term.window'], disabled: !vm.can.terminal, run: () => openOutside(first) },
  ])
  const empty = element('div', 'term-empty', emptyLine, element('div', 'term-actions', first, more))
  empty.update = next => {
    vm = next
    const unavailable = openOutside && !state.terminalsHere
    visible(more, unavailable && state.terminalUpdate)
    if (unavailable) {
      text(emptyLine, words.text[state.terminalUpdate ? 'term.update' : 'term.unavailable'])
      text(first, words.text[state.terminalUpdate ? 'command.update.name' : 'term.window'])
      visible(emptyLine, true)
      visible(first, true)
      enabled(first, state.terminalUpdate || vm.can.terminal)
      return
    }
    const turning = vm.terminals?.waiting || vm.opening
    const line = vm.running ? '' : vm.off && !turning ? label('ai.sandbox_off', { vm: vm.shortName }) : [vm.progress ?? vm.state, vm.step].filter(Boolean).join(' · ')
    text(emptyLine, line)
    visible(emptyLine, line)
    const shown = emptyButton(vm)
    visible(first, shown)
    if (shown) text(first, words[shown])
    enabled(first, shown && vm.can.terminal)
  }
  return empty
}

export function terminalPage(context) {
  const t = words.text
  const mac = /Mac|iPhone|iPad/.test(navigator.platform)
  const chosen = new Map(), focusWanted = new Set(), gone = new Map(), announced = new Set()
  const events = new AbortController(), signal = events.signal
  let vm = null, list = [], current = null, stream = null, send = null, size = null
  const opening = new Set(), expected = new Map()
  let entered = false, back = null, outside = null

  const chips = element('div', 'screen-windows term-chips')
  attr(chips, 'role', 'group')
  attr(chips, 'aria-label', t['group.terminal.name'])
  const plus = addTab(t['term.new'], () => {
    if (plus.getAttribute('aria-disabled') !== 'true') open()
  })
  const external = iconButton('external', t['term.window'], (_, node) => act('terminal', { vm: vm.id, window: true }, node))
  const strip = element('div', 'term-strip', chips, plus, element('span', 'term-space'), external)

  const login = button(t['ai.login_browser'], () => {
    if (safe(current?.link, true)) window.open(current.link, '_blank', 'noopener,noreferrer')
  }, 'button strong')
  const code = button(t['term.paste_code'], async () => {
    const id = current?.id
    input.focus({ preventScroll: true })
    try {
      const value = (await navigator.clipboard.readText()).trim()
      if (value && id === current?.id) ask(id, { type: 'paste', text: value })
    } catch {
      // Without the clipboard, ⌘V or Ctrl+Shift+V in the terminal still pastes.
    }
  }, 'button')
  const sign = element('div', 'term-sign', element('p', '', t['term.sign_in_help']), login, code)

  const input = element('textarea', 'term-input')
  input.autocomplete = 'off'
  input.spellcheck = false
  attr(input, 'autocapitalize', 'off')
  attr(input, 'autocorrect', 'off')
  attr(input, 'rows', 1)
  const hint = element('span', 'term-hint', label('term.leave', { key: leaveKey(mac) }))
  hint.id = context.command ? 'command-leave' : 'term-leave'
  attr(input, 'aria-describedby', hint.id)
  const view = screenOf(input)
  const box = element('div', 'term-box', view.node, hint)

  const endLine = element('p')
  const again = button(t['term.again'], () => reopen(), 'button')
  const end = element('div', 'term-end', endLine, again)
  const spoken = element('p', 'term-hint')
  attr(spoken, 'role', 'status')
  const empty = emptyTerminal(node => {
    if (outside?.vm === vm.id) {
      if (outside.action) return outside.action()
      if (outside.signIn) return act('signInWindow', { vm: vm.id }, node)
      return act('terminal', { vm: vm.id, window: true, folder: outside.folder }, node)
    }
    return act('terminal', { vm: vm.id, window: true }, node)
  }, context.update)
  const node = element('section', 'term-page', strip, sign, box, end, empty, spoken)

  const ask = (id, event, done) => send?.(id, event, done)
  keyboard(input, event => { if (current) ask(current.id, event.type === 'key' ? { ...event, mac } : event) }, {
    preedit: value => view.preedit(value),
    leave: () => {
      const target = context.command ?? chips.querySelector('[aria-current=true]') ?? plus
      // Chrome does not count keys with Ctrl for :focus-visible: the class shows the ring then.
      target.classList.add('keyed')
      target.addEventListener('blur', () => target.classList.remove('keyed'), { once: true })
      target.focus({ focusVisible: true })
    },
    copy: () => {
      const value = view.frame?.copy
      if (value && !document.execCommand('copy')) navigator.clipboard?.writeText(value).catch(() => {})
    },
    selection: () => view.frame?.copy,
    tooLong: () => failure(label('screen.input_failed')),
    // Text is composed at the cursor, which only the end of the history has.
    end: () => { if (current && view.frame && !view.frame.cursor) ask(current.id, { type: 'end' }) },
  }, mac)
  input.addEventListener('focus', () => view.focus(true))
  input.addEventListener('blur', () => {
    view.focus(false)
    view.underline(null)
  })

  // ----- Mouse -----
  let drag = null, clicks = null, held = [], wheel = 0
  const linkKey = e => mac ? e.metaKey : e.ctrlKey
  const mods = e => ({ shift: e.shiftKey, alt: e.altKey, ctrl: e.ctrlKey })
  const buttons = ['left', 'middle', 'right']
  const live = () => current && view.frame && !['ended', 'lost'].includes(current.state)
  view.node.addEventListener('pointerdown', e => {
    if (!current || !view.frame || !buttons[e.button]) return
    e.preventDefault()
    input.focus({ preventScroll: true })
    const { row, col, right } = view.at(e)
    const url = linkKey(e) && view.link({ row, col })
    if (url) {
      if (e.button === 0 && safe(url)) window.open(url, '_blank', 'noopener,noreferrer')
      return
    }
    view.node.setPointerCapture(e.pointerId)
    if (live() && view.frame.modes?.mouse && !e.shiftKey) {
      held.push(buttons[e.button])
      ask(current.id, { type: 'pointer', button: buttons[e.button], down: true, motion: false, row, col, ...mods(e) })
      return
    }
    if (e.button !== 0) return
    const now = performance.now()
    const repeat = clicks && now - clicks.at < CLICKS && clicks.row === row && clicks.col === col
    const count = repeat ? clicks.count % 3 + 1 : 1
    clicks = { at: now, row, col, count }
    ask(current.id, { type: 'select', row, col, right, how: ['cells', 'words', 'lines'][count - 1] })
    drag = { row, col, moved: false }
  })
  view.node.addEventListener('pointermove', e => {
    if (!current || !view.frame) return
    const point = view.at(e)
    view.underline(linkKey(e) ? view.link(point) : null)
    if (drag) {
      if (point.row !== drag.row || point.col !== drag.col) {
        drag.moved = true
        ask(current.id, { type: 'select', ...point, how: null })
      }
    } else if (live() && view.frame.modes?.mouse && !e.shiftKey && held.length) {
      ask(current.id, { type: 'pointer', button: held.at(-1), down: true, motion: true, row: point.row, col: point.col, ...mods(e) })
    }
  })
  view.node.addEventListener('pointerup', e => {
    if (!current || !view.frame) return
    const { row, col } = view.at(e)
    if (drag) {
      if (!drag.moved && clicks?.count === 1) ask(current.id, { type: 'unselect' })
      drag = null
      return
    }
    const name = buttons[e.button]
    if (!held.includes(name)) return
    held = held.filter(b => b !== name)
    ask(current.id, { type: 'pointer', button: name, down: false, motion: false, row, col, ...mods(e) })
  })
  view.node.addEventListener('pointercancel', () => {
    drag = null
    held = []
  })
  view.node.addEventListener('pointerleave', () => view.underline(null))
  view.node.addEventListener('contextmenu', e => { if (view.frame?.modes?.mouse) e.preventDefault() })
  view.node.addEventListener('wheel', e => {
    if (!current || !view.frame) return
    e.preventDefault()
    wheel += e.deltaMode === 1 ? e.deltaY * LINE : e.deltaMode === 2 ? e.deltaY * LINE * 20 : e.deltaY
    const lines = Math.trunc(wheel / LINE)
    if (!lines) return
    wheel -= lines * LINE
    const { row, col } = view.at(e)
    ask(current.id, { type: 'wheel', lines, row, col, ...mods(e) })
  }, { passive: false })
  window.addEventListener('keyup', e => { if (!linkKey(e)) view.underline(null) }, { signal })

  // ----- Size -----
  function measure() {
    const width = box.clientWidth - 20, height = box.clientHeight - 20
    return width > 0 && height > 0 ? view.fit(width, height) : null
  }
  function resized() {
    const fit = measure()
    if (!fit || !current) return
    if (size?.rows === fit.rows && size?.cols === fit.cols) return
    size = fit
    if (!['ended', 'lost'].includes(current.state)) ask(current.id, { type: 'size', ...size })
  }
  const observer = new ResizeObserver(resized)
  observer.observe(box)
  document.fonts?.ready.then(resized)

  // ----- Opening and closing -----
  function expecting(target, id) {
    expected.set(target, { id, until: performance.now() + 4000 })
    chosen.set(target, id)
    focusWanted.add(target)
  }
  function open() {
    if (!state.terminalsHere || !vm?.running || opening.has(vm.id) || list.length >= LIMIT) return
    const target = vm.id, deliver = send
    opening.add(target)
    // The terminal box shows first, so that the new terminal gets its size.
    paint()
    requestAnimationFrame(() => {
      const fit = vm.id === target && entered ? measure() : null
      deliver(null, { type: 'open', ...fit ?? { rows: 24, cols: 80 } }, answer => {
        opening.delete(target)
        if (answer?.id != null) expecting(target, answer.id)
        if (vm.id === target && entered && !signal.aborted) context.render()
      })
    })
  }
  function close(id) {
    if (back?.id === id) back = null
    gone.set(id, vm.id)
    ask(id, { type: 'close' }, (_, failed) => {
      if (failed) gone.delete(id)
    })
    const i = list.findIndex(row => row.id === id)
    list = list.filter(row => row.id !== id)
    if (chosen.get(vm.id) === id) {
      const next = list[i] ?? list[i - 1]
      if (next) chosen.set(vm.id, next.id)
      else chosen.delete(vm.id)
    }
    focusWanted.add(vm.id)
    paint()
  }
  function reopen() {
    const row = current, target = vm.id
    ask(row.id, { type: 'again' }, answer => {
      if (answer?.id == null) return
      if (back?.id === row.id) back.id = answer.id
      expecting(target, answer.id)
      if (vm.id === target && entered && !signal.aborted) context.render()
    })
  }

  function chip(id) {
    const name = element('span', 'term-name')
    const show = button(icon('prompt', 15), () => {
      chosen.set(vm.id, id)
      focusWanted.add(vm.id)
      paint()
    })
    show.append(name)
    const shut = iconButton('close', '', () => close(id))
    const row = element('div', 'screen-window free', show, shut)
    let shown
    row.update = item => {
      if (shown !== item.name) {
        shown = item.name
        name.replaceChildren(...chipName(item.name))
        show.title = item.name
        const tip = words.CLOSE + ' · ' + item.name
        attr(shut, 'aria-label', tip)
        shut.title = tip
      }
      const on = item.id === chosen.get(vm.id)
      row.classList.toggle('focused', on)
      row.classList.toggle('ended', ['ended', 'lost'].includes(item.state))
      attr(show, 'aria-current', on)
    }
    return row
  }

  // ----- The stream -----
  function stop() {
    stream?.abort()
    stream = null
  }
  async function connect() {
    if (stream || !current || document.hidden) return
    const session = stream = new AbortController()
    const id = current.id
    const decoder = new TextDecoder()
    try {
      const reader = await request('terminal?vm=' + encodeURIComponent(vm.id) + '&id=' + id, null, session)
      await packets(reader, bytes => {
        if (stream !== session || bytes[0] !== 1) return
        view.apply(JSON.parse(decoder.decode(bytes.subarray(1))))
        waitingLine()
      })
    } catch {
      // The last whole frame stays on the page.
    }
    if (stream !== session) return
    stream = null
    // The server ends a stream that waits too long: the terminal may well be there still.
    setTimeout(() => { if (current?.id === id && node.isConnected) connect() }, 1000)
  }
  document.addEventListener('visibilitychange', () => document.hidden ? stop() : connect(), { signal })

  // ----- What the page shows -----
  function waitingLine() {
    const key = { waiting: 'guest.starting', starting: 'term.starting', account: 'term.account' }[current?.state]
    view.waiting(key && view.blank ? t[key] : null)
  }

  function choose(row) {
    const changed = current?.id !== row.id
    current = row
    attr(input, 'aria-label', row.name + ' · ' + t['group.terminal.name'])
    if (changed) {
      stop()
      view.reset()
      size = null
      resized()
      connect()
    }
    const over = ['ended', 'lost'].includes(row.state)
    view.node.classList.toggle('over', over)
    if (context.command) {
      waitingLine()
      return
    }
    visible(end, over)
    if (over) {
      const line = row.state === 'lost' ? row.problem || t['term.lost'] : label('term.ended', { code: row.code ?? '?' })
      text(endLine, line)
      enabled(again, vm.running)
      if (!announced.has(row.id)) {
        announced.add(row.id)
        text(spoken, line)
      }
    }
    visible(sign, row.kind === 'signIn')
    if (row.kind === 'signIn') {
      const can = ['starting', 'running'].includes(row.state)
      enabled(login, can && safe(row.link, true))
      enabled(code, can)
    }
    waitingLine()
  }

  function paint() {
    let row = list.find(r => r.id === chosen.get(vm.id))
    const expect = expected.get(vm.id)
    const coming = !row && (opening.has(vm.id) && !list.length ||
      expect && expect.id === chosen.get(vm.id) && performance.now() < expect.until)
    if (!row && !coming) row = list.at(-1)
    if (row) chosen.set(vm.id, row.id)
    visible(strip, state.terminalsHere && (vm.running || list.length))
    rows(chips, list, item => item.id, chip)
    const full = list.length >= LIMIT
    attr(plus, 'aria-disabled', !vm.running || full)
    plus.title = full ? t['term.limit'] : t['term.new']
    attr(plus, 'aria-label', plus.title)
    enabled(external, vm.can.terminal)
    visible(box, row || coming)
    visible(empty, !row && !coming)
    if (row) choose(row)
    else {
      stop()
      current = null
      view.reset()
      visible(end, false)
      visible(sign, false)
      if (coming) view.waiting(t['term.starting'])
      else empty.update(vm)
    }
    if (row && focusWanted.delete(vm.id) && mayFocus(document.activeElement, document.body, node)) {
      input.focus({ preventScroll: true })
    }
  }

  function update(sandbox, start = true) {
    if (vm?.id !== sandbox.id) {
      stop()
      current = null
      send = sender(sandbox.id)
    }
    vm = sandbox
    const all = vm.terminals?.rows ?? []
    for (const [id, target] of gone) {
      if (target === vm.id && !all.some(row => row.id === id)) gone.delete(id)
    }
    list = all.filter(row => !gone.has(row.id))
    const expect = expected.get(vm.id)
    if (expect && (list.some(row => row.id === expect.id) || performance.now() >= expect.until)) expected.delete(vm.id)
    if (!entered) {
      entered = true
      if (tabFocus(document.activeElement)) focusWanted.add(vm.id)
      // The tab opens the first terminal by itself, but not after the person closed the last one.
      if (start && !list.length && !expected.has(vm.id)) open()
    }
    // Back after a sign-in, if the person still looks at it.
    if (back?.vm === vm.id && current?.id === back.id && !list.some(row => row.id === back.id)) {
      const there = back
      back = null
      return context.back(there)
    }
    paint()
  }

  const page = {
    open(answer, signIn) {
      outside = state.terminalsHere ? null : {
        vm: answer.vm, folder: answer.folder, action: answer.outside, signIn,
      }
      if (answer.id != null) expecting(answer.vm, answer.id)
      else focusWanted.add(answer.vm)
      if (signIn && answer.id != null) back = { ...context.where(), vm: answer.vm, id: answer.id }
      context.go(answer.vm)
    },
  }
  if (context.command) {
    vm = { id: '@command' }
    send = sender(vm.id)
    node.classList.add('command-term')
    node.replaceChildren(box)
  } else pages.add(page)

  return {
    node,
    show: update,
    showCommand(row, focus) {
      choose(row)
      if (focus) {
        node.scrollIntoView({ block: 'nearest' })
        input.focus({ preventScroll: true })
      }
    },
    hide() {
      if (!entered) return
      entered = false
      outside = null
      stop()
      current = null
      view.reset()
    },
    dispose() {
      observer.disconnect()
      current = null
      pages.delete(page)
      events.abort()
      stop()
    },
  }
}
