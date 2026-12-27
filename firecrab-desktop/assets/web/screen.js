import { attr, button, closeMenu, dialog, element, failure, icon, iconButton, menuButton, request, rows, screenStream, state, svg, text, visible, words } from './app.js'
import { label } from './ai.js'
import { copy, installDetails, task } from './guest-actions.js'
import { appIcon } from './guest-apps.js'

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
  const row = element('div', 'screen-remove', element('p', '', label('ai.screen.kept')),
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

function sender(vm) {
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
      // A lost response may still have pressed a key on the guest.
      const give = [...events, ...pending].some(event => event.type === 'give')
      pending = recovering ? [] : [{ type: 'release' }]
      if (!recovering && give) pending.push({ type: 'give' })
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
      if (event.type === 'release' || event.type === 'give') pending = pending.filter(e => e.type !== 'text')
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
  const address = addressField()
  address.hidden = true
  const status = element('span', 'screen-announcement')
  attr(status, 'role', 'status')
  function hide() {
    if (document.activeElement === address) open.focus()
    address.hidden = true
  }
  const open = button(label('ai.screen.address'), () => {
    if (request.busy()) return
    if (address.hidden) {
      address.hidden = false
      address.focus()
    } else if (request.submit()) hide()
  }, 'button')
  const request = openRequest(address, open, event)
  address.onkeydown = e => {
    if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); if (!e.repeat) open.click() }
    if (e.key === 'Escape') { e.stopPropagation(); hide() }
  }
  const apps = appMenu(event, () => request.busy())
  apps.hidden = true
  let shown = [true, {}], free = false
  // An old helper cannot open an app, and only a free screen offers one.
  function offer() {
    const [empty, data] = shown
    visible(apps, !empty && data.list != null && apps.count() > 0 && free)
  }
  const node = element('div', 'screen-controls', size, apps, address, open, status)
  node.offer = (installed, can) => {
    apps.offer(installed)
    free = can
    offer()
  }
  node.show = (empty, data) => {
    shown = [empty, data]
    offer()
    const opening = !empty && Boolean(data.opening)
    const previous = request.busy()
    request.update(opening, data.problem)
    if (empty || opening) hide()
    open.hidden = empty
    open.classList.toggle('screen-loading', opening)
    const name = opening ? openingLabel(data) : label('ai.screen.address')
    attr(open, 'aria-label', name)
    attr(open, 'aria-busy', opening)
    if (opening) text(status, name)
    else if (previous && !request.busy()) text(status, data.problem || label('scene.auto.done'))
  }
  node.reset = () => {
    clearTimeout(pending)
    pending = null
    request.reset()
    text(status, '')
    address.hidden = true
    address.value = ''
    apps.hidden = true
  }
  node.update = (width, height) => {
    const value = width + ' × ' + height
    if (!width || !height || size.value === value || document.activeElement === size || pending) return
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
  input.inputMode = 'url'
  input.autocomplete = 'off'
  input.required = true
  input.maxLength = 4096
  input.placeholder = label('ai.screen.scheme')
  attr(input, 'aria-label', label('ai.screen.address'))
  return input
}

function openingLabel(data) {
  return data.host ? label('ai.screen.opening', { host: data.host }) : label('ai.screen.opening_any')
}

function openRequest(address, open, event) {
  let timer, opening = false
  function busy() { return opening || timer != null }
  function reset() {
    if (timer != null) clearTimeout(timer)
    timer = null
    opening = false
    attr(open, 'aria-disabled', false)
  }
  function submit() {
    if (busy() || !address.reportValidity()) return false
    attr(open, 'aria-disabled', true)
    timer = setTimeout(reset, 2000)
    event({ type: 'open', address: address.value })
    return true
  }
  function update(active, problem) {
    if (timer != null && (active || problem)) {
      clearTimeout(timer)
      timer = null
    }
    opening = active
    attr(open, 'aria-disabled', busy())
  }
  return { busy, submit, update, reset }
}

function emptyScreen(event, focus) {
  const title = element('strong', '', label('ai.screen.empty'))
  const help = element('p', '', label('ai.screen.empty_help'))
  const address = addressField()
  const open = button(label('word.open'), () => request.submit(), 'button strong')
  const request = openRequest(address, open, event)
  const row = element('div', 'screen-address', address, open)
  const waiting = element('p', 'screen-loading')
  attr(waiting, 'role', 'status')
  const tiles = appTiles(event)
  const node = element('div', 'screen-empty', title, help, row, tiles, waiting)
  node.dir = document.documentElement.dir || 'ltr'
  node.inert = true
  address.onkeydown = e => {
    if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); if (!e.repeat) open.click() }
  }
  // The field and button must never send keyboard or pointer events to the sandbox.
  for (const type of ['pointerdown', 'pointerup', 'pointermove', 'wheel', 'contextmenu']) {
    node.addEventListener(type, e => e.stopPropagation())
  }
  // The document never hears this press, so the menu closes here.
  node.addEventListener('pointerdown', e => { if (!tiles.contains(e.target)) closeMenu() })
  let shown = false, apps = [], offered = false
  function fill() { tiles.update(offered ? apps : []) }
  function update(data, picture, other) {
    const live = data.kind === 'on'
    if (live && data.windows == null) return shown
    const empty = live && data.windows === 0
    request.update(Boolean(data.opening), data.problem)
    if (live && shown && !empty && !picture) return true
    node.classList.toggle('shown', empty)
    node.inert = !empty
    // The previous contents stay visible until the fade ends.
    if (empty) {
      if (!shown) address.value = ''
      const canOpen = !data.opening && !other && data.holder !== 'Agent'
      visible(title, !data.opening)
      visible(help, canOpen)
      visible(row, canOpen)
      offered = canOpen && data.list != null
      fill()
      visible(waiting, data.opening)
      if (data.opening) text(waiting, openingLabel(data))
      const active = document.activeElement
      if (focus && !shown && canOpen && (!active || active === document.body || active === address)) {
        address.focus({ preventScroll: true })
      }
    }
    if (live || data.kind === 'lost') focus = false
    shown = empty
    return empty
  }
  return { node, update, offer(next) { apps = next; fill() }, blur() { focus = false; request.reset() } }
}

// Sway names a window by its app id, which is usually the name of the desktop file.
function owner(apps, window) {
  const app = window.app.toLowerCase()
  return app ? apps.find(a => a.id.toLowerCase() === app || a.id.split('.').at(-1).toLowerCase() === app) : undefined
}

function appMenu(event, busy) {
  const marks = new Map()
  let apps = []
  const node = menuButton(false, () => apps.map(app => {
    const mark = marks.get(app.id) ?? appIcon()
    marks.set(app.id, mark)
    mark.update(app)
    return { id: app.id, label: app.name, mark, disabled: busy(), run: () => event({ type: 'app', id: app.id }) }
  }), label('ai.screen.open_app'))
  node.offer = next => {
    apps = next
    for (const id of marks.keys()) if (!apps.some(app => app.id === id)) marks.delete(id)
  }
  node.count = () => apps.length
  return node
}

// Up to eight apps, and all of them in the menu after the tiles.
function appTiles(event) {
  const grid = element('div', 'screen-tiles')
  const more = appMenu(event, () => false)
  const node = element('div', 'screen-apps', grid, more)
  node.hidden = true
  function tile() {
    const mark = appIcon()
    const name = element('span')
    const item = button(mark, (_, __, clicks) => { if (clicks < 2) event({ type: 'app', id: item.key }) }, 'screen-tile')
    item.append(name)
    item.update = app => {
      mark.update(app)
      text(name, app.name)
      item.title = app.name
    }
    return item
  }
  node.update = apps => {
    visible(node, apps.length > 0)
    rows(grid, apps.slice(0, 8), app => app.id, tile)
    more.offer(apps)
    visible(more, apps.length > 8)
  }
  return node
}

// One chip per window. Only a free screen can bring a window to the front or close it.
function windowStrip(event) {
  const node = element('div', 'screen-windows')
  attr(node, 'role', 'group')
  attr(node, 'aria-label', label('ai.screen.windows'))
  node.hidden = true
  let free = false, front
  // Windows past an edge fade out there.
  function edges() {
    const at = Math.abs(node.scrollLeft), most = node.scrollWidth - node.clientWidth
    node.classList.toggle('before', at > 1)
    node.classList.toggle('after', most - at > 1)
  }
  node.addEventListener('scroll', edges, { passive: true })
  function chip(id) {
    const mark = appIcon()
    const name = element('span')
    const show = button(mark, (_, __, clicks) => { if (free && clicks < 2) event({ type: 'window', id, close: false }) })
    show.append(name)
    const close = iconButton('close', '', (_, __, clicks) => { if (free && clicks < 2) event({ type: 'window', id, close: true }) })
    const row = element('div', 'screen-window', show, close)
    row.update = ({ window, app }) => {
      const title = window.title || app?.name || window.app
      text(name, title)
      show.title = title
      mark.update(app ?? { name: window.app })
      row.classList.toggle('focused', window.focused)
      row.classList.toggle('free', free)
      attr(show, 'aria-current', window.focused)
      attr(show, 'aria-disabled', !free)
      const tip = label('ai.screen.close_window', { name: title })
      attr(close, 'aria-label', tip)
      close.title = tip
      visible(close, free)
    }
    return row
  }
  node.update = (list, apps, can) => {
    free = can
    visible(node, list?.length > 0)
    rows(node, (list ?? []).map(window => ({ window, app: owner(apps, window) })), item => item.window.id, chip)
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
  if (!active && data.at != null) {
    const at = new Date(data.at).toLocaleString(document.documentElement.lang || undefined)
    info.append(element('p', '', [data.title, at].filter(Boolean).join(' · ')))
  }
  const offer = (key, run) => info.append(button(label(key), run, 'button'))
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
  if (data.recheck) offer('screen.recheck', () => event({ type: 'check' }))
  if (data.space) offer('sidebar.linux_images', () => context.images())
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
  let vm, head, enabled, conn, send, current, control, timer, taking
  const event = input => send?.(input)
  const menu = controls(event)
  const sheet = emptyScreen(event, focus)
  frame.append(sheet.node)
  const cancel = button(label('ai.screen.paste'), () => {}, 'button')
  cancel.hidden = true
  const release = keyboard(input, cancel, e => { if (current?.controlling) event(e) })
  const who = element('span')
  const buttons = element('div', 'work-hold-actions')
  const holder = element('div', 'work-hold', element('i'), who, buttons)
  let dismissed = false
  try { dismissed = localStorage.getItem('screenTrustClosed') === '1' } catch {}
  const close = iconButton('close', words.CLOSE, () => {
    dismissed = true
    trust.hidden = true
    try { localStorage.setItem('screenTrustClosed', '1') } catch {}
  })
  const trust = element('div', 'screen-trust', element('p', '', label('ai.screen.trust')), close)
  function notice(live) {
    visible(trust, live && !dismissed && allows(vm, 'Command'))
  }
  const strip = windowStrip(event)
  frame.classList.add('menu-room')
  const node = element('div', 'screen-view', element('div', 'screen-stage', strip, frame), info, holder, trust, cancel)
  let installed = []
  function offer() {
    const live = current?.kind === 'on'
    const free = live && !current.elsewhere && current.holder !== 'Agent' && !head?.following
    strip.update(live ? current.list : null, installed, free)
    menu.offer(installed, free)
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
    if (!current?.controlling) {
      const take = buttons.firstElementChild
      take?.classList.add('suggest')
      clearTimeout(timer)
      timer = setTimeout(() => take?.classList.remove('suggest'), 600)
      return
    }
    if (!mouseButton(e.button)) return
    e.preventDefault()
    frame.setPointerCapture(e.pointerId)
    input.focus({ preventScroll: true })
    position(e)
    event({ type: 'button', button: mouseButton(e.button), down: true })
  }
  frame.onpointermove = e => { if (current?.controlling) position(e) }
  frame.onpointerup = e => {
    if (!current?.controlling || !mouseButton(e.button)) return
    position(e)
    event({ type: 'button', button: mouseButton(e.button), down: false })
  }
  frame.onpointercancel = () => { if (current?.controlling) event({ type: 'release' }) }
  frame.oncontextmenu = e => e.preventDefault()
  frame.onwheel = e => {
    if (!current?.controlling) return
    e.preventDefault()
    event({ type: 'scroll', dx: Math.round(e.deltaX), dy: Math.round(e.deltaY) })
  }

  function update(data, picture = false) {
    const before = current
    const live = data.kind === 'on'
    const mine = live && data.mine && data.holder === 'Person'
    current = data
    const other = (data.owned || data.holder === 'Person') && !data.mine
    const wasMine = before?.controlling
    current.controlling = mine
    current.elsewhere = other
    frame.dataset.holder = live ? data.holder : 'Nobody'
    frame.classList.toggle('dim', !live)
    input.disabled = !mine
    const active = document.activeElement
    if (!live || data.problem || (active && active !== document.body && active !== taking)) taking = null
    if (mine && !wasMine && taking && data.windows > 0) input.focus({ preventScroll: true })
    if (mine) taking = null
    if (!mine && wasMine) release()
    visible(menu, live && !other && data.holder !== 'Agent')
    visible(frame, live || (data.kind === 'lost' || data.prepare) && !canvas.hidden)
    const empty = sheet.update(data, picture, other)
    menu.show(empty, data)
    notice(live)
    visible(holder, live)
    if (live) {
      const name = data.agent ?? label('ai.agent')
      const recover = other && data.recoverable
      const description = recover ? label('ai.screen.disconnected') : other ? label('ai.screen.other') : mine ? label(data.idle ? 'ai.screen.wait' : 'scene.work.mine')
        : data.holder === 'Agent' ? label('ai.hold.agent', { agent: name }) : label('ai.screen.nobody')
      text(who, description)
      who.title = description
      holder.dataset.tone = data.holder === 'Agent' ? 'Now' : 'Quiet'
      const mode = recover ? 'recover' : (other && data.owned) || head?.following ? null : mine ? 'give' : 'take'
      if (control !== mode) {
        buttons.replaceChildren()
        control = mode
        for (const op of recover ? ['take', 'give'] : mode ? [mode] : []) {
          buttons.append(button(label(op === 'give' ? 'scene.work.give' : 'ai.hold.take'), (_, el, n) => {
            if (n >= 2 || !el.isConnected) return
            taking = op === 'take' ? el : null
            event({ type: op })
          }, mine ? 'button strong' : 'button'))
        }
      }
    }
    status(info, data, event, context, vm, () => {
      if (conn) event({ type: 'retry' })
      else start()
    })
    mouse.draw(live && data.holder === 'Agent' && data.pointer?.who === 'Agent' && data.pointer, data.agent, canvas.width, canvas.height)
    offer()
  }

  function stop() {
    if (enabled) sheet.blur()
    taking = null
    if (current?.controlling) { release(); event({ type: 'release' }) }
    if (conn) {
      screenStream(false)
      send.close(conn)
    }
    conn = null
    send = null
    current = null
    info.pending = false
    strip.hidden = true
    menu.hidden = true
    menu.reset()
    clearTimeout(timer)
  }

  async function start() {
    if (!enabled || conn || document.hidden) return
    const session = conn = new AbortController()
    screenStream(true)
    send = sender(vm)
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
  window.addEventListener('blur', () => { if (current?.controlling) { release(); event({ type: 'release' }) } }, { signal: signal.signal })
  function show(id, chat, on) {
    if (vm !== id || !on && enabled) {
      stop()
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
    if (current) notice(current.kind === 'on')
    start()
  }
  function dispose() {
    enabled = false
    stop()
    signal.abort()
    canvas.width = 0
    node.remove()
    menu.remove()
  }
  return { node, menu, show, dispose }
}
