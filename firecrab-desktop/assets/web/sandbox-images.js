import { act, attr, button, dialog, element, enabled, foldFilm, icon, input, mark, menuButton, newSandbox, rows, seenFilm, state, text, visible, words } from './app.js'
import { Film } from './scene.js'
import { playButton } from './scenes.js'
import { showMeter } from './meter.js'

const label = key => words.text['simages.' + key]
const title = row => [row.name, row.version].filter(Boolean).join(' ')

function logo(node, key, on = true) {
  if (key === 'linux') {
    if (node.dataset.mark !== 'box') node.replaceChildren(icon('box', 24))
    node.dataset.mark = 'box'
  } else mark(node, { logo: key, on }, 28)
}

function remove(byKey, items) {
  const lines = items.map(row => element('div', 'image-pair', element('bdi', '', title(row)), element('span', '', row.size)))
  const aliases = items.map(row => row.alias)
  dialog(byKey, 'delete-images', label(items.length === 1 ? 'delete' : 'clean'), [
    element('div', 'image-delete-list', ...lines), element('p', '', label('again')),
  ], words.DELETE, node => {
    node.close()
    act('deleteImages', { aliases: state.sandboxImages.rows.filter(row => !row.blocked && aliases.includes(row.alias)).map(row => row.alias) })
  }, ok => {
    enabled(ok, state.sandboxImages.rows.some(row => !row.blocked && aliases.includes(row.alias)))
  })
}

function imageRow() {
  let row
  const badge = element('span', 'row-icon')
  const name = element('bdi')
  const version = element('small')
  const size = element('span', 'row-state')
  const used = element('span', 'image-used')
  const reason = element('span')
  const retry = button(words.text['word.try_again'], key => remove(key, [row]), 'button')
  const error = element('div', 'image-error image-pair', reason, retry)
  const menu = menuButton(false, () => [
    { id: 'create', label: words.text['command.vm create.name'] + '…', run: key => newSandbox(key, undefined, row.alias) },
    { id: 'delete', label: words.DELETE + (row.blocked ? ' · ' + row.blocked : '…'),
      disabled: Boolean(row.blocked), separate: true, run: key => remove(key, [row]) },
  ])
  menu.classList.add('row-end')
  const node = element('div', 'list-row with-picture', badge, element('strong', 'row-title', name, version), size, used, menu, error)
  node.update = item => {
    row = item
    logo(badge, row.logo)
    text(name, row.name)
    text(version, row.version)
    text(size, row.size)
    text(used, row.used)
    text(reason, row.error || '')
    visible(retry, row.error && !row.blocked)
    visible(error, row.error)
    node.title = row.tip
    attr(menu, 'aria-label', title(row) + ' · ' + words.text['word.more'])
  }
  return node
}

function downloadRow() {
  let data
  const grey = element('span')
  const color = element('span')
  const name = element('strong')
  const percent = element('bdi')
  const details = element('div', 'image-progress')
  const retry = button(words.text['word.try_again'], () => act('importImage', { reference: data.reference }), 'button')
  const head = element('div', 'image-pair', name, percent)
  const body = element('div', 'image-transfer', head, details)
  const node = element('div', 'list-row with-picture', element('span', 'row-icon image-filling', grey, color), body, retry)
  node.update = item => {
    data = item
    logo(grey, item.logo, false)
    logo(color, item.logo)
    color.style.clipPath = 'inset(' + (100 * (1 - (item.meter.fraction ?? 0))) + '% 0 0)'
    text(name, item.name)
    text(percent, item.meter.percent)
    showMeter(details, item.meter.text, item.failed ? null : item.meter)
    visible(retry, item.failed)
    node.classList.toggle('failed', item.failed)
    node.title = item.reference
  }
  return node
}

function pick(start) {
  let reference
  const badge = element('span')
  const name = element('bdi')
  const size = element('small')
  const node = button('', () => start(reference), 'image-choice')
  node.append(badge, name, size)
  node.update = item => {
    reference = item.reference
    logo(badge, item.logo)
    text(name, item.name)
    text(size, item.size)
    enabled(node, !item.have)
    node.title = [item.name, item.size].filter(Boolean).join(' · ')
  }
  return node
}

export function imagesPage() {
  const head = element('div', 'image-pair', element('h1', '', words.text['sidebar.linux_images']))
  const trigger = playButton(head)
  const film = element('div', 'ai-scene')
  const field = input('')
  field.placeholder = label('find')
  attr(field, 'aria-label', field.placeholder)
  const picks = element('div', 'image-picks')
  const editor = element('div', 'image-editor', field, picks)
  editor.hidden = true
  const add = button('＋ ' + label('add'), () => toggle(editor.hidden), 'button strong')
  head.append(add)
  function toggle(open) {
    editor.hidden = !open
    attr(add, 'aria-expanded', open)
    field.value = ''
    update()
    if (open) field.focus()
    else add.focus()
  }
  function start(reference) {
    if (!reference) return
    toggle(false)
    act('importImage', { reference })
  }
  field.addEventListener('input', update)
  editor.addEventListener('keydown', event => {
    if (event.isComposing) return
    if (event.key === 'Escape') toggle(false)
    else if (event.target === field && event.key === 'Enter') start(field.value.trim())
    else return
    event.preventDefault()
    event.stopPropagation()
  })
  const note = element('p')
  const active = element('div')
  const list = element('div')
  const used = element('span')
  const unused = () => state.sandboxImages.rows.filter(row => !row.blocked)
  const clean = button('', key => remove(key, unused()), 'button')
  const foot = element('footer', 'image-pair', used, clean)
  const node = element('section', 'list-rows', head, film, element('p', '', words.text['group.image.about']), editor, active, list, note, foot)
  const { scenes, labels } = words.films
  const stop = scenes.image && Film.card(film, [scenes.image], labels, {
    open: state.open_films.includes('scene.image'), trigger, fold: foldFilm, seen: seenFilm,
  })
  function update() {
    const data = state.sandboxImages
    const query = field.value.trim().toLowerCase()
    if (!editor.hidden) rows(picks, data.picks.filter(p => (p.name + ' ' + p.reference).toLowerCase().includes(query)), p => p.reference, () => pick(start))
    rows(active, data.downloads, d => d.reference, downloadRow)
    rows(list, data.rows, row => row.alias, imageRow)
    text(note, data.error || (data.loaded ? words.text['cimages.empty'] : words.LOADING))
    visible(note, data.error || (!data.rows.length && !data.downloads.length && editor.hidden))
    visible(foot, data.rows.length)
    text(used, data.used)
    text(clean, data.clean)
    visible(clean, unused().length)
  }
  return { node, update, dispose: () => stop?.() }
}
