import { meter, showMeter } from './meter.js'
import { sizeFields } from './numbers.js'
import { personal } from './icons.js'
import { act, attr, button, dialog, element, enabled, icon, iconButton, input, mark, state, text, visible, words } from './app.js'
import { imageSearch } from './plan.js'
import { sign } from './sidebar.js'

export function validName(value) {
  return /^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,62}$/.test(value)
}

function field(title, control, ...notes) {
  const tag = control.matches('input, select') ? 'label' : 'div'
  return element(tag, 'field', element('span', '', title), control, ...notes)
}

function imageCard(image, choose) {
  const label = element('bdi', '', image.title)
  const card = button(label, () => choose(image.key), 'linux-card')
  card.title = image.name
  card.dataset.key = image.key
  mark(card, { logo: image.logo, on: true }, 26)
  if (!image.installed && image.size) {
    const size = new Intl.NumberFormat(words.lang, { style: 'unit', unit: 'megabyte', maximumFractionDigits: 1 })
    card.append(element('small', '', size.format(image.size / 1000000)))
  }
  if (image.warning) card.append(element('small', '', image.warning))
  if (image.untested) card.append(element('small', '', words.text['sandbox.untested']))
  card.bar = meter()
  card.append(card.bar)
  return card
}

export function createSandbox(byKey, preset, created, alias) {
  const name = input(state.name)
  name.dir = 'ltr'
  const problem = element('span', 'problem')
  const small = element('span', 'problem')
  const error = element('p', 'problem')
  const hint = element('p', 'muted')
  const loading = element('p', '', words.LOADING)
  const network = element('select')
  attr(network, 'aria-label', words.NETWORK)
  const chosen = element('span', 'identity', network)
  const networkRow = field(words.NETWORK, chosen)
  const networkIcon = () => personal(chosen, 'net:' + network.value, 'line:globe', 18, true)
  network.addEventListener('change', networkIcon)
  const cards = element('div', 'linux-cards')
  const numbers = sizeFields(() => refresh())
  numbers.reset(state.sandboxRules, [preset.cpu, preset.memory * 1024, preset.disk])
  const options = element('div', 'size-options', ...numbers.fields.map((f,i) =>
    element('div', 'number-row', element('span', '', [words.CPU, words.MEMORY, words.DISK][i]), f.row)))
  options.hidden = true
  const expand = button(words.text['sizes.options'], () => {
    options.hidden = !options.hidden
    attr(expand, 'aria-expanded', !options.hidden)
    refresh()
  }, 'size-toggle')
  expand.append(icon('right'))
  attr(expand, 'aria-expanded', false)
  const query = input('')
  attr(query, 'aria-label', words.LINUX)
  query.placeholder = words.FIND_MORE
  const back = iconButton('left', words.BACK, () => {
    search.hidden = true
    cards.hidden = false
    key = before
    unavailable = false
    refresh()
    more.focus()
  })
  const search = element('div', 'linux-search', back, imageSearch(query, pick))
  search.hidden = true
  let key, before, seen, unavailable = false
  const more = button(sign('search'), () => {
    before = key
    key = null
    unavailable = false
    cards.hidden = true
    search.hidden = false
    query.value = ''
    query.focus()
    refresh()
  }, 'linux-card')
  more.append(words.FIND_MORE)
  query.addEventListener('input', () => {
    key = null
    unavailable = false
    refresh()
  })

  function pick(item) {
    const images = state.choices.images
    const installed = images.find(row => row.installed && row.reference === item.value.replaceAll(/[:/]/g, '-'))
    const image = installed ?? images.find(row => row.reference === item.value)
    key = image?.key ?? (item.download ? 'catalog:' + item.value : null)
    unavailable = !key
    refresh()
    if (key) name.focus()
    else query.focus()
  }

  function update(ok) {
    if (!state.vms) return false
    const value = name.value.trim()
    const taken = state.vms.some(vm => vm.name === value)
    const valid = validName(value)
    text(problem, taken ? words.taken : valid ? '' : words.invalid)
    visible(problem, problem.textContent)
    attr(name, 'aria-invalid', !problem.hidden)
    const choices = state.choices
    visible(loading, !choices)
    visible(error, unavailable || choices?.error)
    text(error, unavailable ? words.text['sandbox.unavailable'] : choices?.error ?? '')
    visible(networkRow, choices?.showNetwork)
    // Progress changes several times a second. Keep keyboard focus on the card.
    const signature = JSON.stringify(choices, (field, value) => field === 'meter' ? undefined : value)
    if (choices?.images && seen !== signature) {
      const previous = network.value
      network.replaceChildren(...choices.networks.map(([id, label, note]) => {
        const option = element('option', '', note ? label + ' · ' + note : label)
        option.value = id
        option.selected = id === previous
        return option
      }))
      networkIcon()
      if (!seen) key = alias ? 'image:' + alias : choices.images[0]?.key
      seen = signature
      const visibleImages = choices.images.filter(row => !row.more)
      const selected = choices.images.find(row => row.key === key)
      if (selected?.more) visibleImages.splice(6, 1, selected)
      cards.replaceChildren(...visibleImages.map(row => imageCard(row, next => {
        key = next
        refresh()
      })), more)
    }
    for (const card of cards.children) {
      if (card === more) continue
      attr(card, 'aria-pressed', card.dataset.key === key)
      card.bar.update(choices?.images?.find(row => row.key === card.dataset.key)?.meter)
    }
    const picked = choices?.images?.find(row => row.key === key)
    const line = picked?.meter
    showMeter(hint, line ? [line.text, line.percent].join(' ') : picked?.hint ?? '', line)
    visible(hint, picked?.hint || line)
    const rules = [...state.sandboxRules]
    rules[2] = { ...rules[2], min: Math.max(1, picked?.min || 0) }
    const values = numbers.update(rules)
    const validSize = values.every(n => n != null)
    text(small, validSize || !options.hidden ? '' : picked && values[2] == null ? picked.problem : words.text['sizes.invalid'])
    visible(small, small.textContent)
    enabled(ok, validSize && problem.hidden && small.hidden && choices?.images && (picked || key?.startsWith('catalog:')) && !state.creating)
  }

  function create(node, _, control) {
    const [cpu, ramMib, disk] = numbers.fields.map(field => field.value())
    const fields = { name: name.value.trim(), cpu, ramMib, disk, image: key }
    if (network.selectedIndex > 0) fields.network = network.value
    act('create', fields, control).then(creation => {
      if (!creation) return
      node.close()
      created(creation)
    })
  }
  const contents = [loading, error, cards, search, hint, field(words.NAME, name, problem),
    field(words.text['sandbox.size'], numbers.group, small), expand, options, networkRow]
  const refresh = dialog(byKey, 'new', words.NEW, contents, words.text['sandbox.create_start'], create, update)
  name.addEventListener('input', refresh)
  name.focus()
  name.select()
  act('choices')
}
