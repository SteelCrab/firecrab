import { attr, button, element, icon, request, state, svg, text, words } from './app.js'

export function podbagMark(size, bag = false) {
  const mark = svg('svg', { class: 'podbag', width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true })
  mark.append(svg('use', { href: bag ? '#podbag-bag' : '#film-podbag' }))
  return mark
}

const pictures = new Map()

function drawing(value, size, on = true) {
  const item = words.icons.find(item => item.value === value)
  if (!item) {
    const img = element('img', 'personal')
    img.alt = ''
    img.width = img.height = size
    img.classList.toggle('on', on)
    if (!pictures.has(value)) pictures.set(value, request('picture?' + value.slice(4)))
    pictures.get(value).then(({ data }) => { img.src = data }).catch(() => pictures.delete(value))
    return img
  }
  return glyph(item, size, on)
}

export function glyph(item, size, on = true) {
  const value = item.value
  const mark = svg('svg', { class: 'personal', width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true })
  mark.classList.toggle('on', on)
  if (value.startsWith('line:')) mark.setAttribute('stroke-width', 1.5)
  else mark.classList.add('solid')
  for (const name of ['light', 'dark', 'card', 'selected', 'selectedDark']) {
    mark.style.setProperty('--art-' + name, item[name])
  }
  mark.append(svg('path', { d: item.path ?? words.logos[value.slice(5)].outline }))
  return mark
}

export function personal(node, key, original, size, on) {
  node.dataset.iconKey = key
  node.dataset.original = original
  node.dataset.size = size
  node.dataset.on = on
  const value = state.icons[key] ?? original
  const stamp = value + '/' + size + '/' + on
  if (node.dataset.mark === stamp) return
  node.dataset.mark = stamp
  const image = drawing(value, size, on)
  const first = node.firstElementChild
  if (first?.matches('.personal,svg.attention')) first.replaceWith(image)
  else node.prepend(image)
}

// Search results and open command forms can live longer than a poll.
export function refreshIcons() {
  const used = new Set(Object.values(state.icons))
  for (const value of pictures.keys()) if (!used.has(value)) pictures.delete(value)
  for (const node of document.querySelectorAll('[data-icon-key]')) {
    const { iconKey, original, size, on } = node.dataset
    personal(node, iconKey, original, Number(size), on === 'true')
  }
  document.querySelector('.icon-palette')?.position()
}

export function changeButton(size) {
  const node = button('', () => choose(node), 'change-icon')
  node.title = words.text['icon.change']
  attr(node, 'aria-label', node.title)
  attr(node, 'aria-haspopup', 'dialog')
  node.update = (key, original, on = true) => personal(node, key, original, size, on)
  if (size > 40) {
    const pencil = svg('svg', { width: 15, height: 15, viewBox: '0 0 24 24', 'stroke-width': 1.6, 'aria-hidden': true })
    pencil.append(svg('path', { d: 'M5 19l.8-3.6L15.6 5.6l2.8 2.8L8.6 18.2z' }))
    node.classList.add('big')
    node.append(element('i', '', pencil))
  }
  return node
}

export function choose(opener, vm) {
  const key = vm ? 'vm:' + vm.id : opener.dataset.iconKey
  const original = vm ? vm.defaultIcon : opener.dataset.original
  const current = state.icons[key] ?? original
  const input = element('input')
  input.type = 'file'
  input.hidden = true
  input.accept = 'image/png'
  const tiles = element('div', 'icon-tiles')
  const warning = element('div', 'problem')
  attr(warning, 'role', 'alert')
  const popup = element('dialog', 'icon-palette', tiles, warning, input)
  attr(popup, 'aria-label', words.text['icon.change'])
  function problem(error) {
    text(warning, words.text[error])
    popup.position()
  }
  async function save(value) {
    if (popup.inert) return
    if (value instanceof Blob && value.size > 2 * 1024 * 1024) return problem('icon.large')
    popup.inert = true
    try {
      const data = value instanceof Blob ? value : { value: value === original ? null : value }
      const reply = await request('icon?target=' + encodeURIComponent(key), data)
      if (reply.error) return problem(reply.error)
      popup.close()
    } catch (error) {
      problem(error.status === 413 ? 'icon.large' : 'settings.save_failed')
    } finally {
      popup.inert = false
    }
  }
  input.addEventListener('change', () => {
    const file = input.files[0]
    input.value = ''
    if (file) save(file)
  })
  const buttons = []
  function tile(value, name, active) {
    const node = button(value ? drawing(value, 22) : icon('plus'), () => value ? save(value) : input.click())
    node.title = name
    attr(node, 'aria-label', name)
    attr(node, 'aria-pressed', active)
    node.tabIndex = active ? 0 : -1
    buttons.push(node)
    tiles.append(node)
  }
  tile(original, words.text['icon.default'], original === current)
  const rest = words.icons.filter(item => item.value !== original)
  for (const item of rest) if (item.value.startsWith('line:')) tile(item.value, item.name, current === item.value)
  const divider = buttons.length
  tiles.append(element('hr'))
  for (const item of rest) if (item.value.startsWith('logo:')) tile(item.value, item.name, current === item.value)
  tile(null, words.text['icon.png'], current.startsWith('png:'))
  popup.position = () => {
    if (!opener.getClientRects().length || (vm ? opener.key !== vm.id : opener.dataset.iconKey !== key)) return popup.close()
    const rect = opener.getBoundingClientRect()
    const facts = opener.closest('.card-top')?.querySelector('.card-facts')
    const clear = (facts?.getBoundingClientRect().bottom ?? rect.bottom) + 6
    const below = clear + popup.offsetHeight <= innerHeight - 10 ? clear : rect.bottom + 6
    const above = rect.top - popup.offsetHeight - 6
    const right = innerWidth - popup.offsetWidth - 10
    const edge = words.dir === 'rtl' ? rect.right - popup.offsetWidth : rect.left
    popup.style.left = Math.max(10, Math.min(edge, right)) + 'px'
    popup.style.top = (below + popup.offsetHeight <= innerHeight - 10 ? below : Math.max(10, above)) + 'px'
  }
  popup.addEventListener('keydown', event => {
    event.stopPropagation()
    const i = buttons.indexOf(event.target)
    if (i < 0 || !event.key.startsWith('Arrow')) return
    event.preventDefault()
    const right = words.dir === 'rtl' ? -1 : 1
    const next = {
      ArrowUp: i < divider ? i : i < divider + 8 ? Math.min(i - divider, divider - 1) : i - 8,
      ArrowDown: i + (i < divider ? divider : 8),
      ArrowLeft: i - right,
      ArrowRight: i + right,
    }[event.key]
    const node = buttons[Math.max(0, Math.min(next, buttons.length - 1))]
    buttons[i].tabIndex = -1
    node.tabIndex = 0
    node.focus()
  })
  popup.addEventListener('pointerdown', event => {
    const { left, right, top, bottom } = popup.getBoundingClientRect()
    if (event.clientX < left || event.clientX >= right || event.clientY < top || event.clientY >= bottom) popup.close()
  })
  popup.addEventListener('close', () => {
    window.removeEventListener('resize', popup.position)
    window.removeEventListener('scroll', popup.position, true)
    popup.remove()
    attr(opener, 'aria-expanded', false)
    opener.focus({ preventScroll: true })
  })
  document.body.append(popup)
  attr(opener, 'aria-expanded', true)
  popup.showModal()
  popup.position()
  window.addEventListener('resize', popup.position)
  window.addEventListener('scroll', popup.position, true)
  buttons.find(node => node.tabIndex === 0).focus()
}
