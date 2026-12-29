import { meter, showMeter } from './meter.js'
import { personal } from './icons.js'
import { act, attr, button, dialog, element, enabled, iconButton, input, mark, state, text, visible, words } from './app.js'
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
  const sizes = element('div', 'sandbox-sizes')
  const facts = element('span')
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
  let key, before, size = preset, seen, unavailable = false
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

  for (const option of words.sizes) {
    const node = button(option.name, () => { size = option; refresh() })
    node.title = option.text
    sizes.append(node)
  }
  sizes.append(facts)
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
    words.sizes.forEach((option, i) => attr(sizes.children[i], 'aria-pressed', option === size))
    text(facts, size.facts)
    const picked = choices?.images?.find(row => row.key === key)
    const line = picked?.meter
    showMeter(hint, line ? [line.text, line.percent].join(' ') : picked?.hint ?? '', line)
    visible(hint, picked?.hint || line)
    text(small, picked && size.disk < picked.min ? picked.problem : '')
    visible(small, small.textContent)
    enabled(ok, problem.hidden && small.hidden && choices?.images && (picked || key?.startsWith('catalog:')) && !state.creating)
  }

  function create(node, _, control) {
    const { cpu, memory, disk } = size
    const fields = { name: name.value.trim(), cpu, memory, disk, image: key }
    if (network.selectedIndex > 0) fields.network = network.value
    act('create', fields, control).then(creation => {
      if (!creation) return
      node.close()
      created(creation)
    })
  }
  const contents = [loading, error, cards, search, hint, field(words.NAME, name, problem),
    field(words.text['sandbox.size'], sizes, small), networkRow]
  const refresh = dialog(byKey, 'new', words.NEW, contents, words.text['sandbox.create_start'], create, update)
  name.addEventListener('input', refresh)
  name.focus()
  name.select()
  act('choices')
}
