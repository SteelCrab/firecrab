import { attr, button, copy, dialog, element, failure, icon, iconButton, request, rows, screenStream, state, svg, text, visible, words } from './app.js'
import { action, label } from './ai.js'
import { installDetails, task } from './guest-actions.js'
import { appIcon } from './guest-apps.js'
import { stepIcon } from './work.js'
import { addTab } from './terminal.js'

const sizes = [['ai.screen.desktop', 1280, 800], ['guide.large', 1920, 1200], ['ai.screen.phone', 390, 844]]

export function allows(vm, reach) {
  const rule = state.ai?.vms[vm]?.rights.rows.find(r => r.reach === reach)?.rule
  return Boolean(rule && rule !== 'Block')
}

export function removeScreen(vm) {
  let requested = false
  const remove = button(label('screen.remove'), byKey => ask(byKey), 'button')
  function ask(byKey, reason) {
    const name = state.vms.find(v => v.id === vm)?.name
    if (!name) return
    const problem = element('p', 'error')
    problem.setAttribute('role', 'alert')
    problem.hidden = !reason
    if (reason) text(problem, reason)
    dialog(byKey, 'delete-screen', label('ai.screen.remove', { vm: name }),
      [...['ai.screen.kept', 'ai.screen.signout'].map(key => element('p', '', label(key))), problem],
      label('screen.remove'), async (node, _, control) => {
        control.disabled = true
        try {
          const result = await request('screen', { vm, events: [{ type: 'remove' }] })
          if (!result.problem) {
            requested = true
            return node.close()
          }
          text(problem, result.problem)
        } catch {
          text(problem, label('screen.failed'))
        } finally {
          problem.hidden = false
          control.disabled = false
        }
      }, () => Boolean(state.vms.find(v => v.id === vm)))
  }
  const error = element('p', 'error')
  attr(error, 'role', 'alert')
  const row = element('div', 'screen-remove',
    element('div', '', element('p', '', label('ai.screen.signout')), remove), error)
  row.update = data => {
    visible(row, data.screenInstalled)
    remove.disabled = Boolean(data.screenRemoving)
    text(remove, data.screenWaiting || label(remove.disabled ? 'screen.removing' : 'screen.remove'))
    text(error, data.screenRemovalError || '')
    visible(error, data.screenRemovalError)
    if (requested && (!data.screenInstalled || data.screenRemovalError)) {
      requested = false
      if (data.screenRefused && row.isConnected && !document.querySelector('dialog[open]')) {
        ask(false, data.screenRemovalError)
      }
    }
  }
  return row
}

// Packet boundaries are independent of network reads.
export async function packets(reader, receive) {
  const prefix = new Uint8Array(4)
  const length = new DataView(prefix.buffer)
  let part = prefix, at = 0, memory = new Uint8Array(0)
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) return
      let index = 0
      while (index < value.length) {
        const n = Math.min(value.length - index, part.length - at)
        part.set(value.subarray(index, index + n), at)
        index += n
        at += n
        if (at !== part.length) continue
        at = 0
        if (part === prefix) {
          const size = length.getUint32(0, true)
          if (!size || size > 64 * 1024 * 1024) throw Error()
          if (memory.length < size) memory = new Uint8Array(size)
          part = memory.subarray(0, size)
        } else {
          receive(part)
          part = prefix
        }
      }
    }
  } finally {
    reader.releaseLock()
  }
}

function picture(canvas) {
  const ctx = canvas.getContext('2d', { alpha: false })
  let patch
  return bytes => {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
    const width = view.getUint16(1, true), height = view.getUint16(3, true)
    const x = view.getUint16(5, true), y = view.getUint16(7, true)
    const w = view.getUint16(9, true), h = view.getUint16(11, true)
    if (!w || !h || width * height > 16777216 || x + w > width || y + h > height ||
        13 + w * h * 4 !== bytes.length) throw Error()
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }
    if (patch?.width !== w || patch.height !== h) patch = ctx.createImageData(w, h)
    const data = patch.data
    for (let i = 13, j = 0; i < bytes.length; i += 4, j += 4) {
      data[j] = bytes[i + 2]
      data[j + 1] = bytes[i + 1]
      data[j + 2] = bytes[i]
      data[j + 3] = 255
    }
    ctx.putImageData(patch, x, y)
    canvas.hidden = false
  }
}

function sender(vm, failed) {
  let pending = [], busy = false, frame, last = 0, finish
  async function send(recovering = false) {
    if (busy || !pending.length) return
    busy = true
    const wait = last + 1000 / 60 - performance.now()
    if (pending.length === 1 && pending[0].type === 'move' && wait > 0) {
      busy = false
      if (!frame) frame = setTimeout(() => { frame = 0; send() }, wait)
      return
    }
    // Keep escaped text below the request limit even on a slow connection.
    const stop = pending.findIndex(e => e.type === 'text')
    const events = pending.splice(0, stop < 0 ? 64 : Math.min(64, stop + 1))
    if (events.some(e => e.type === 'move')) last = performance.now()
    try {
      await request('screen', { vm, events })
      recovering = false
    } catch (e) {
      if ([...events, ...pending].some(e => ['app', 'open'].includes(e.type))) failed?.()
      // A lost response may still have pressed a key on the guest.
      pending = recovering ? [] : [{ type: 'release' }]
      recovering = true
      if (e.status !== 409) failure(label('screen.input_failed'))
    } finally {
      busy = false
      if (pending.length) send(recovering)
      else finish?.()
    }
  }
  function queue(event) {
    if (event.type === 'stopPaste') {
      pending = pending.filter(e => e.type !== 'text')
      return
    }
    if (event.type === 'move') {
      if (pending.at(-1)?.type === 'move') pending.pop()
      pending.push(event)
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; send() })
    } else {
      if (event.type === 'release') pending = pending.filter(e => e.type !== 'text')
      pending.push(event)
      send()
    }
  }
  // The server accepts a release only while the tab is still watching.
  queue.close = session => {
    finish = () => session.abort()
    if (!busy && !pending.length) finish()
  }
  return queue
}

const special = {
  Backspace: 0xff08, Tab: 0xff09, Enter: 0xff0d, Escape: 0xff1b, Delete: 0xffff,
  Home: 0xff50, ArrowLeft: 0xff51, ArrowUp: 0xff52, ArrowRight: 0xff53, ArrowDown: 0xff54,
  PageUp: 0xff55, PageDown: 0xff56, End: 0xff57, Insert: 0xff63, CapsLock: 0xffe5,
  ShiftLeft: 0xffe1, ShiftRight: 0xffe2, ControlLeft: 0xffe3, ControlRight: 0xffe4,
  AltLeft: 0xffe9, AltRight: 0xffea, MetaLeft: 0xffeb, MetaRight: 0xffec,
}

function symbol(event) {
  if (special[event.code]) return special[event.code]
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(event.key)) return 0xffbd + Number(event.key.slice(1))
  if (Array.from(event.key).length !== 1) return
  const point = event.key.codePointAt(0)
  return point < 256 ? point : 0x1000000 + point
}

function keyboard(input, cancel, event) {
  const mac = /Mac|iPhone|iPad/.test(navigator.platform)
  const held = new Map()
  let composing = false, pasting = 0, deferred, rightAlt = false
  function lift(code) {
    const keys = held.get(code)
    if (!keys) return
    held.delete(code)
    for (const key of keys) event({ type: 'key', key, down: false })
  }
  function liftShortcuts() {
    // macOS can omit the letter keyup while Command is held.
    for (const [code, keys] of held) if (keys.length === 2) lift(code)
  }
  function liftModifiers() {
    liftShortcuts()
    for (const code of held.keys()) if (/^(Alt|Control|Shift|Meta)/.test(code)) lift(code)
  }
  function release() {
    for (const keys of held.values()) for (const key of keys) event({ type: 'key', key, down: false })
    held.clear()
    rightAlt = false
    deferred = null
    input.value = ''
    input.classList.remove('composing')
    composing = false
    pasting++
    cancel.hidden = true
  }
  input.onblur = () => {
    release()
    event({ type: 'release' })
  }
  input.addEventListener('compositionstart', () => {
    composing = true
    input.classList.add('composing')
  })
  input.addEventListener('compositionend', e => {
    if (composing && e.data) event({ type: 'text', text: e.data })
    composing = false
    input.classList.remove('composing')
    input.value = ''
  })
  input.oninput = e => {
    if (e.isComposing || composing) return
    if (deferred && e.inputType === 'insertText' && e.data) {
      event({ type: 'text', text: e.data })
      deferred = null
    } else if (deferred && ['insertLineBreak', 'insertParagraph'].includes(e.inputType)) {
      for (const down of [true, false]) event({ type: 'key', key: 0xff0d, down })
      deferred = null
    }
    input.value = ''
  }
  input.onkeydown = e => {
    if (mac) liftShortcuts()
    // The key that commits a composition can also insert a separator.
    if (e.isComposing || composing || e.keyCode === 229) {
      deferred = e.code
      return
    }
    deferred = null
    if (mac && (e.code === 'MetaLeft' || e.code === 'MetaRight')) return
    if (e.code === 'AltRight') rightAlt = true
    const altGr = e.getModifierState?.('AltGraph') || rightAlt
    if ((e.altKey || altGr) && !e.metaKey && (!e.ctrlKey || altGr) &&
        Array.from(e.key).length === 1 && e.key !== ' ' &&
        e.code !== 'Key' + e.key.toUpperCase() && e.code !== 'Digit' + e.key) {
      e.preventDefault()
      e.stopPropagation()
      liftModifiers()
      event({ type: 'text', text: e.key })
      return
    }
    if (e.ctrlKey || e.metaKey) {
      if (['KeyJ', 'KeyK', 'KeyV'].includes(e.code)) return
      if (mac && e.metaKey && !/^Key[CXAZLTWFR]$/.test(e.code)) return
    }
    const key = symbol(e)
    if (!key) return
    e.preventDefault()
    e.stopPropagation()
    if (held.has(e.code)) return
    const keys = mac && e.metaKey ? [0xffe3, key] : [key]
    for (const key of keys) event({ type: 'key', key, down: true })
    held.set(e.code, keys.reverse())
  }
  input.onkeyup = e => {
    if (e.code === 'AltRight') rightAlt = false
    if (mac && (!e.metaKey || e.key === 'Meta')) liftShortcuts()
    if (deferred === e.code) deferred = null
    if (held.has(e.code)) e.preventDefault()
    lift(e.code)
  }
  cancel.onpointerdown = e => e.preventDefault()
  cancel.onclick = () => { pasting++; cancel.hidden = true; event({ type: 'stopPaste' }) }
  input.onpaste = async e => {
    e.preventDefault()
    const value = e.clipboardData?.getData('text/plain')?.replace(/\r\n?/g, '\n')
    if (!value) return
    const encoded = new TextEncoder().encode(value)
    if (encoded.length > 100 * 1024) return failure(label('screen.input_failed'))
    liftModifiers()
    const paste = ++pasting
    const chars = Array.from(value)
    cancel.hidden = false
    for (let n = 0; n < chars.length && pasting === paste; n += 1500) {
      event({ type: 'text', text: chars.slice(n, n + 1500).join('') })
      await new Promise(requestAnimationFrame)
    }
    if (pasting === paste) cancel.hidden = true
  }
  return release
}

function pointer() {
  const arrow = svg('svg', { width: 19, height: 22, viewBox: '0 0 19 22', 'aria-hidden': true })
  arrow.append(svg('path', { d: 'M1 1L17 13H10L7 20Z' }))
  const name = element('bdi')
  const node = element('div', 'screen-pointer', arrow, name)
  let pressed
  function draw(point, provider, w, h) {
    visible(node, point)
    if (!point) return
    text(name, provider)
    node.style.transform = 'translate(' + point.x * 100 / w + '%, ' + point.y * 100 / h + '%)'
    node.classList.toggle('inset', point.x > w * .8)
    if (point.down && !pressed) {
      node.classList.add('click')
      setTimeout(() => node.classList.remove('click'), 200)
    }
    pressed = point.down
  }
  return { node, draw }
}

function controls(event) {
  const size = element('select')
  attr(size, 'aria-label', label('sandbox.size'))
  for (const [key, w, h] of sizes) {
    const option = element('option', '', w + ' × ' + h)
    option.title = label(key)
    size.append(option)
  }
  let keyboard = false, pending
  size.onkeydown = () => { keyboard = true }
  size.onpointerdown = () => { keyboard = false }
  size.onchange = () => {
    clearTimeout(pending)
    const option = sizes[size.selectedIndex]
    if (!option) return
    const resize = () => {
      pending = null
      event({ type: 'size', w: option[1], h: option[2] })
    }
    if (keyboard) pending = setTimeout(resize, 400)
    else resize()
  }
  const node = element('div', 'screen-controls', stepIcon('Screen'), size)
  node.show = (empty, data) => {
    visible(node, !empty && data.kind === 'on')
    size.disabled = Boolean(data.opening)
  }
  node.reset = () => {
    clearTimeout(pending)
    pending = null
  }
  node.update = (width, height) => {
    const value = width + ' × ' + height
    if (!width || !height) return
    size.title = value
    if (size.value === value || document.activeElement === size || pending) return
    if (size.length > sizes.length) size.remove(sizes.length)
    if (!sizes.some(([, w, h]) => w === width && h === height)) {
      const current = element('option', '', value)
      current.disabled = true
      size.append(current)
    }
    size.value = value
  }
  return node
}

function addressField() {
  const input = element('input')
  input.dir = 'ltr'
  input.autocapitalize = 'off'
  input.autocomplete = 'off'
  input.required = true
  input.maxLength = 4096
  input.placeholder = label('ai.screen.find')
  attr(input, 'aria-label', input.placeholder)
  return input
}

function openingLabel(data) {
  return data.host ? label('ai.screen.opening', { host: data.host }) : label('ai.screen.opening_any')
}

function emptyScreen(event, focus, find, redraw) {
  const field = addressField()
  const open = button(label('word.open'), () => submit(), 'button strong')
  const row = element('div', 'screen-address', field, open)
  const waiting = element('p', 'screen-loading')
  const reason = element('p', 'screen-error')
  const tiles = element('div', 'screen-tiles')
  const site = element('span')
  const globe = button(stepIcon('Globe'), () => launch(null), 'screen-globe')
  globe.append(site)
  const grid = element('div', 'screen-apps', globe, tiles)
  attr(waiting, 'role', 'status')
  attr(reason, 'role', 'status')
  const node = element('div', 'screen-empty', row, reason, grid, waiting)
  node.dir = document.documentElement.dir || 'ltr'
  node.inert = true
  for (const type of ['pointerdown', 'pointerup', 'pointermove', 'wheel', 'contextmenu']) {
    node.addEventListener(type, e => e.stopPropagation())
  }
  let shown = false, added = false, apps = [], choices = [], canList = false, last
  let query = 0, searching = false, queued = false, pending = false, acknowledged = false, launchId
  let marked = 0, address, error, initial = true, wantFocus = false, dirty = true
  function problem(value) {
    error = value
    text(reason, value || '')
    visible(reason, value)
  }
  function launch(app) {
    if (searching || pending || last?.opening || node.inert) return
    if (!app && !address) return
    pending = true
    launchId = last?.launch
    added = false
    acknowledged = false
    problem(null)
    field.blur()
    event(app ? { type:'app', id:app.id } : { type:'open', address:field.value })
    redraw()
  }
  function submit() {
    if (searching) { queued = true; return }
    if (choices.length) launch(choices[marked])
  }
  function tile() {
    const mark = appIcon()
    const name = element('span')
    const item = button(mark, () => launch(item.app), 'screen-tile')
    item.append(name)
    item.update = app => {
      item.app = app
      mark.update(app)
      text(name, app.name)
      item.title = app.name
    }
    return item
  }
  function highlight(byKey) {
    const items = Array.from(tiles.children)
    if (address) items.unshift(globe)
    items.forEach((item, i) => {
      item.classList.toggle('marked', marked === i)
      item.classList.toggle('keyed', byKey && marked === i)
      attr(item, 'aria-pressed', marked === i)
    })
    if (byKey) items[marked]?.scrollIntoView({ block:'nearest' })
  }
  function display(matches, result) {
    address = result?.address
    marked = result?.first ?? 0
    choices = address ? [null, ...matches] : matches
    visible(globe, address)
    if (address) text(site, label('ai.screen.open_url', { address:field.value }))
    rows(tiles, matches, app => app.id, tile)
    visible(grid, choices.length)
    problem(!choices.length && field.value ? label('ai.screen.no_match') : null)
    highlight(false)
  }
  async function search() {
    const turn = ++query
    const typed = field.value
    dirty = false
    queued = searching = false
    if (!typed) return display(canList ? apps : [])
    searching = true
    try {
      const result = await find(typed)
      if (turn !== query || typed !== field.value) return
      const byId = new Map(apps.map(app => [app.id, app]))
      display(result.apps.map(id => byId.get(id)).filter(Boolean), result)
      searching = false
      if (queued) submit()
    } catch {
      if (turn !== query) return
      searching = false
      display([])
      problem(label('screen.input_failed'))
    }
  }
  field.oninput = search
  field.onkeydown = e => {
    if (e.isComposing) return
    if (e.key === 'Enter') { e.preventDefault(); if (!e.repeat) submit(); return }
    if (!choices.length || searching) return
    const rtl = node.dir === 'rtl'
    const step = { ArrowUp:-1, ArrowDown:1, ArrowLeft:rtl ? 1 : -1, ArrowRight:rtl ? -1 : 1 }[e.key]
    if (step) {
      e.preventDefault()
      marked = (marked + step + choices.length) % choices.length
      highlight(true)
    }
  }
  function dismiss() {
    added = wantFocus = false
    field.value = ''
    query++
    dirty = true
    redraw()
  }
  node.onkeydown = e => {
    if (e.key !== 'Escape' || e.isComposing || !added) return
    e.stopPropagation()
    e.preventDefault()
    dismiss()
  }
  function update(data, picture) {
    const live = data.kind === 'on'
    if (live && data.windows == null) return shown
    if (live && shown && last?.windows === 0 && data.windows && !picture && !added) return true
    // An immediate repaint on retry still contains the preceding error.
    const failed = data !== last && data.problem
    last = data
    if (pending && data.opening) acknowledged = true
    if (pending && !data.opening && (failed || acknowledged || data.launch !== launchId)) {
      pending = false
      if (data.problem) {
        added = Boolean(data.windows)
        problem(data.problem)
      } else if (data.windows) dirty = true
    }
    const empty = live && (added || !data.windows)
    node.classList.toggle('shown', empty)
    node.inert = !empty
    if (empty) {
      if (!shown && initial) field.value = ''
      const loading = pending || data.opening && !added
      open.disabled = Boolean(data.opening)
      visible(row, !loading)
      visible(waiting, loading)
      if (loading) {
        visible(grid, false)
        visible(reason, false)
        text(waiting, openingLabel(data))
      } else {
        if (canList !== (data.list != null)) dirty = true
        canList = data.list != null
        if (dirty) search()
        visible(grid, choices.length)
        visible(reason, error)
        const active = document.activeElement
        if (wantFocus || focus && !shown && (!active || active === document.body || active === field)) {
          field.focus({ preventScroll:true })
        }
        wantFocus = false
      }
    } else if (shown && !pending) {
      initial = true
      dirty = true
    }
    if (empty) initial = false
    if (live || data.kind === 'lost') focus = false
    shown = empty
    return empty
  }
  return {
    node, update, dismiss,
    open() { added = wantFocus = dirty = true; redraw() },
    added: () => added,
    busy: () => pending,
    offer(next) {
      if (next.length === apps.length && next.every((a, i) => a.id === apps[i].id && a.name === apps[i].name && a.icon === apps[i].icon)) return
      apps = next
      dirty = true
      if (shown && !pending && !last?.opening) search()
    },
    save() { return added ? field.value : null },
    restore(value) {
      query++
      last = null
      field.value = value ?? ''
      added = value != null
      initial = !added
      pending = shown = false
      dirty = true
      problem(null)
    },
    blur() {
      focus = searching = queued = false
      dirty = true
      query++
    },
  }
}

function revealWindow(target, list) {
  const matches = list.filter(w => target.id != null ? w.id === target.id : w.title === target.title)
  if (matches.length === 1 && !matches[0].focused) return matches[0].id
}

// Sway names a window by its app id, which is usually the name of the desktop file.
function owner(apps, window) {
  const app = window.app.toLowerCase()
  return app ? apps.find(a => a.id.toLowerCase() === app || a.id.split('.').at(-1).toLowerCase() === app) : undefined
}

function windowStrip(event) {
  const node = element('div', 'screen-windows')
  attr(node, 'role', 'group')
  attr(node, 'aria-label', label('ai.screen.windows'))
  node.hidden = true
  let free = false, front, count
  // Windows past an edge fade out there.
  function edges() {
    const at = Math.abs(node.scrollLeft), most = node.scrollWidth - node.clientWidth
    node.classList.toggle('before', at > 1)
    node.classList.toggle('after', most - at > 1)
  }
  node.addEventListener('scroll', edges, { passive: true })
  function chip(id) {
    const mark = appIcon(() => stepIcon(id === -1 ? 'Screen' : 'App'))
    const plus = element('span', 'screen-plus', icon('plus', 16))
    const name = element('span')
    const dot = element('i', 'screen-used')
    const show = button(mark, (_, __, clicks) => { if (free && clicks < 2) event({ type: 'window', id, close: false }) })
    show.append(plus, name, dot)
    const close = iconButton('close', '', (_, __, clicks) => { if (free && clicks < 2) event({ type: 'window', id, close: true }) })
    const row = element('div', 'screen-window', show, close)
    row.update = ({ window, app }) => {
      const title = window.title || app?.name || window.app || label('scene.all.screen')
      visible(dot, window.used)
      attr(show, 'aria-label', window.used ? title + ' · ' + label('ai.screen.used', { agent:window.used }) : title)
      row.classList.toggle('opening', Boolean(window.opening))
      visible(mark, !window.opening && !window.newTab)
      visible(plus, !window.opening && window.newTab)
      text(name, title)
      show.title = title
      if (!window.newTab) mark.update(app ?? { id, name: window.app })
      row.classList.toggle('focused', window.focused)
      row.classList.toggle('free', free)
      attr(show, 'aria-current', window.focused)
      attr(show, 'aria-disabled', !free)
      const tip = label('ai.screen.close_window', { name: title })
      attr(close, 'aria-label', tip)
      close.title = tip
      visible(close, free && (!window.newTab || count > 1) && !window.legacy)
    }
    return row
  }
  node.update = (list, apps, can) => {
    count = list?.length ?? 0
    free = can
    visible(node, list?.length > 0)
    rows(node, (list ?? []).map(window => ({ window, app: window.app && owner(apps, window) })), item => item.window.id, chip)
    // The window that comes to the front also comes into view.
    const focused = list?.find(window => window.focused)?.id
    const row = Array.from(node.children).find(row => row.key === focused)
    if (focused !== front && row) {
      front = focused
      const box = node.getBoundingClientRect(), at = row.getBoundingClientRect()
      if (at.left < box.left) node.scrollLeft -= box.left - at.left
      else if (at.right > box.right) node.scrollLeft += at.right - box.right
    }
    edges()
  }
  return node
}

function status(info, data, event, context, vm, reconnect) {
  const active = data.kind === 'on'
  visible(info, !active || data.problem)
  if (info.hidden) return
  const description = data.problem || data.message
  const key = JSON.stringify([data.kind, description, data.detail, data.at, data.title, data.preview, data.repair, data.review, data.recheck, data.start, vm])
  if (info.key === key) return
  info.key = key
  info.classList.toggle('preparing', data.kind === 'preparing')
  info.replaceChildren(element('p', '', description ?? ''))
  if (!active && data.kind !== 'missing' && data.at != null) {
    const at = new Date(data.at).toLocaleString(document.documentElement.lang || undefined)
    info.append(element('p', '', [data.title, at].filter(Boolean).join(' · ')))
  }
  const offer = (key, run) => {
    const kind = key === 'screen.recheck' ? 'button quiet' : data.recheck ? 'button strong' : 'button'
    info.append(button(label(key), run, kind))
  }
  if (data.kind === 'preparing') offer('ai.stop', () => event({ type: 'cancel' }))
  if (data.prepare || data.review) {
    const ask = () => {
      if (data.start) return event({ type: 'prepare' })
      const view = data.review
      if (!view) {
        info.pending = vm
        event({ type: 'preview' })
        return
      }
      info.pending = false
      const details = installDetails(view)
      dialog(false, 'guest-question', view.title, [details], view.button, node => {
        if (view.short || info.key !== key) return
        info.pending = vm
        node.close()
        event({ type: 'prepare' })
      }, ok => { ok.disabled = Boolean(view.short) || info.key !== key || !info.isConnected })
    }
    offer(data.preview ? 'screen.preview' : 'screen.setup', ask)
    if (data.review && info.pending === vm && !document.querySelector('dialog[open]')) ask()
  } else if (data.kind !== 'preparing') info.pending = false
  if (data.repair) offer('guest.repair', () => task(vm, { kind: 'repair' }, () => event({ type: 'check' })))
  if (data.space) offer('sidebar.linux_images', () => context.images())
  if (data.recheck) offer('screen.recheck', () => event({ type: 'check' }))
  if (data.kind === 'off') offer('ai.screen.start', () => event({ type: 'retry' }))
  if (data.kind === 'lost') offer('ai.help.reconnect', reconnect)
  if (data.kind === 'failed') info.append(button(label('screen.recheck'), () => event({ type: 'retry' }), 'button'))
  if (data.detail) {
    info.append(element('details', '', element('summary', '', label('word.more')),
      element('pre', '', data.detail), button(icon('copy'), (_, control) => copy(data.detail, control), 'icon')))
  }
}

export function screenView(context, focus) {
  const canvas = element('canvas')
  const input = element('textarea', 'screen-input')
  input.autocomplete = 'off'
  input.spellcheck = false
  input.tabIndex = -1
  attr(input, 'aria-label', label('scene.all.screen'))
  const mouse = pointer()
  const frame = element('div', 'screen-frame', canvas, mouse.node, input)
  const info = element('div', 'screen-info')
  const signal = new AbortController()
  let vm, head, enabled, conn, send, current, reveal, showing = false
  const event = input => send?.(input)
  const menu = controls(event)
  function redraw() {
    if (current) update(current)
  }
  const sheet = emptyScreen(event, focus, async text =>
    request('screen', { vm, events:[{ type:'find', text }] }), redraw)
  frame.append(sheet.node)
  const cancel = button(label('ai.screen.paste'), () => {}, 'button')
  cancel.hidden = true
  const release = keyboard(input, cancel, event)
  const who = element('span')
  const buttons = element('div', 'screen-status-actions')
  const dot = element('i')
  const statusLine = element('div', 'screen-status', dot, who, buttons)
  attr(who, 'role', 'status')
  const focused = () => showing && document.activeElement === input
  function notice() {
    const keys = focused() && document.hasFocus()
    const id = head?.running && !head.following ? head.id : null
    const agent = current?.holder === 'Agent'
    const active = keys || agent
    visible(statusLine, showing && (active || id))
    frame.title = showing && !active ? label('ai.screen.click') : ''
    if (!showing) return
    visible(dot, active)
    visible(who, active)
    const name = current.agent ?? label('ai.agent')
    text(who, keys ? label('ai.screen.keys') : agent ? label('ai.screen.together', { agent: name }) : '')
    who.title = label(keys ? 'ai.screen.release' : 'ai.screen.share')
    dot.title = keys && head && allows(vm, 'Command') ? label('ai.screen.trust') : who.title
    attr(dot, 'aria-label', dot.title)
    statusLine.dataset.tone = keys ? 'Keys' : 'Now'
    if (buttons.chat !== id) {
      buttons.chat = id
      buttons.replaceChildren()
      if (id) buttons.append(button(label('ai.stop'), (_, control) => action({ op: 'stop', chat: id }, control), 'button'))
    }
  }
  input.addEventListener('focus', notice)
  input.addEventListener('blur', () => queueMicrotask(notice))
  window.addEventListener('focus', notice, { signal: signal.signal })
  function remember() {
    if (!vm) return
    const draft = sheet.save()
    if (draft != null) context.tabs.set(vm, draft)
    else context.tabs.delete(vm)
  }
  const strip = windowStrip(change => {
    context.picked(vm)
    reveal = null
    if (!change.id) {
      if (change.close) sheet.dismiss()
      else sheet.open()
    } else {
      if (!change.close && sheet.added()) sheet.dismiss()
      if (change.id > 0) event(change)
    }
  })
  const plus = addTab(label('ai.screen.add_tab'), () => {
    context.picked(vm)
    reveal = null
    sheet.open()
  })
  const bar = element('div', 'screen-bar', strip, plus, menu)
  frame.classList.add('menu-room')
  const node = element('div', 'screen-view', element('div', 'screen-stage', frame), info, statusLine, cancel)
  let installed = []
  function offer() {
    const live = current?.kind === 'on'
    const busy = live && (current.opening || sheet.busy())
    const fresh = !live || !showing || busy
    const windows = live ? (current.list ?? []).map(item => ({
      ...item, focused:item.focused && !fresh, used:item.focused && current.holder === 'Agent' && current.agent,
    })) : []
    if (live && current.windows && !windows.length) {
      windows.push({ id:-1, legacy:true, focused:!fresh, title:label('scene.all.screen') })
    }
    if (fresh) windows.push({
      id:0, newTab:true, focused:true, opening:busy,
      title:busy ? current.host || label('ai.screen.opening_any') : label('ai.screen.new_tab'),
    })
    visible(plus, live && !fresh)
    strip.update(windows, installed, live && !busy)
    sheet.offer(installed)
  }
  const paint = picture(canvas)
  node.hidden = menu.hidden = canvas.hidden = true
  function position(e) {
    const box = canvas.getBoundingClientRect()
    const x = Math.max(0, Math.min(canvas.width - 1, Math.floor((e.clientX - box.left) * canvas.width / box.width)))
    const y = Math.max(0, Math.min(canvas.height - 1, Math.floor((e.clientY - box.top) * canvas.height / box.height)))
    input.style.left = Math.min(85, 100 * x / canvas.width) + '%'
    input.style.top = Math.min(90, 100 * y / canvas.height) + '%'
    event({ type: 'move', x, y })
  }
  const mouseButton = i => ['left', 'middle', 'right'][i]
  frame.onpointerdown = e => {
    if (!showing) return
    if (!mouseButton(e.button)) return
    e.preventDefault()
    frame.setPointerCapture(e.pointerId)
    input.focus({ preventScroll: true })
    position(e)
    event({ type: 'button', button: mouseButton(e.button), down: true })
  }
  frame.onpointermove = e => { if (focused()) position(e) }
  frame.onpointerup = e => {
    if (!focused() || !mouseButton(e.button)) return
    position(e)
    event({ type: 'button', button: mouseButton(e.button), down: false })
  }
  frame.onpointercancel = () => { if (focused()) event({ type: 'release' }) }
  frame.oncontextmenu = e => e.preventDefault()
  frame.onwheel = e => {
    if (!focused()) return
    e.preventDefault()
    event({ type: 'scroll', dx: Math.round(e.deltaX), dy: Math.round(e.deltaY) })
  }

  function update(data, picture = false) {
    const live = data.kind === 'on'
    current = data
    if (live && data.list && !data.opening && reveal) {
      const id = revealWindow(reveal, data.list)
      reveal = null
      if (id) event({ type:'window', id, close:false })
    }
    frame.dataset.holder = live ? data.holder : 'Nobody'
    frame.classList.toggle('dim', !live)
    visible(frame, live || data.kind === 'lost' && !canvas.hidden)
    const empty = sheet.update(data, picture)
    frame.classList.toggle("sheet", empty)
    showing = live && !empty
    if (!showing && document.activeElement === input) input.blur()
    input.disabled = !showing
    menu.show(empty, sheet.busy() ? { ...data, opening:true } : data)
    notice()
    status(info, empty && live ? { ...data, problem:null } : data, event, context, vm, () => {
      if (conn) event({ type: 'retry' })
      else start()
    })
    mouse.draw(live && data.holder === 'Agent' && data.pointer?.who === 'Agent' && data.pointer, data.agent, canvas.width, canvas.height)
    offer()
  }

  function stop() {
    if (enabled) sheet.blur()
    if (focused()) { release(); event({ type: 'release' }) }
    if (conn) {
      screenStream(false)
      send.close(conn)
    }
    conn = null
    send = null
    current = null
    showing = false
    info.pending = false
    strip.hidden = true
    menu.hidden = true
    menu.reset()
  }

  async function start() {
    if (!enabled || conn || document.hidden) return
    const session = conn = new AbortController()
    screenStream(true)
    send = sender(vm, () => {
      if (conn === session && current) update({ ...current, problem:label('screen.input_failed'), opening:false })
    })
    const decoder = new TextDecoder()
    try {
      const reader = await request('screen?vm=' + encodeURIComponent(vm), null, session)
      await packets(reader, bytes => {
        if (conn !== session) return
        screenStream(true)
        if (bytes[0] === 0) update(JSON.parse(decoder.decode(bytes.subarray(1))))
        if (bytes[0] === 1) {
          paint(bytes)
          menu.update(canvas.width, canvas.height)
          if (current) update(current, true)
        }
      })
    } catch {
      // A partial packet has no visible effect. Keep the last complete frame.
    } finally {
      if (conn === session) {
        stop()
        update({ kind: 'lost', message: label('screen.lost') })
      }
    }
  }
  document.addEventListener('visibilitychange', () => document.hidden ? stop() : start(), { signal: signal.signal })
  window.addEventListener('pagehide', stop, { signal: signal.signal })
  window.addEventListener('pageshow', start, { signal: signal.signal })
  window.addEventListener('blur', () => { if (focused()) { release(); event({ type: 'release' }) } notice() }, { signal: signal.signal })
  function show(id, chat, on) {
    if (vm !== id || !on && enabled) {
      reveal = null
      remember()
      stop()
      sheet.restore(context.tabs.get(id))
      canvas.hidden = true
      canvas.width = 0
      input.value = ''
      info.key = null
    }
    vm = id
    head = chat
    enabled = on
    // The installed apps come with the state while this tab looks at the work page.
    const apps = state.inside?.vms?.[id]?.apps?.rows
    installed = Array.isArray(apps) ? apps.filter(app => typeof app.id === 'string' && app.id && app.name) : []
    offer()
    visible(node, on)
    if (!on) return
    if (current) notice()
    start()
  }
  function dispose() {
    remember()
    enabled = false
    stop()
    signal.abort()
    canvas.width = 0
    node.remove()
    menu.remove()
  }
  return { node, menu:bar, show, dispose, picture(target) {
    reveal = target
    sheet.dismiss()
  } }
}
