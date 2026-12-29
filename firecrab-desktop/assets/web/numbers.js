import { attr, button, element, input, text, words } from './app.js'
import { displayAmount, readAmount, stepAmount, selectedSize, fitsSize, presetCpu } from './amount.js'

let count = 0
const tr = key => words.text[key]

export function amountField(label, changed) {
  const field = input('')
  field.dir = 'ltr'
  const hint = element('span', 'number-hint')
  hint.id = 'number-hint-' + ++count
  attr(hint, 'aria-live', 'polite')
  attr(field, 'aria-describedby', hint.id)
  attr(field, 'aria-label', label)
  const unit = element('span', 'number-unit')
  let rule, exact
  const value = () => rule ? readAmount(rule, field.value, words.lang, exact) : null
  function set(n) {
    exact = n
    field.value = n == null ? '' : displayAmount(rule, n, words.lang)
  }
  function step(up) {
    const n = stepAmount(rule, value(), up)
    if (n == null) return
    set(n)
    changed()
  }
  function arrow(up) {
    let timer, repeated
    const node = button(up ? '+' : '−', byKey => { if (byKey || !repeated) step(up) })
    node.type = 'button'
    attr(node, 'aria-label', tr(up ? 'sizes.increase' : 'sizes.decrease').replace('{field}', label))
    node.onpointerdown = event => {
      if (event.button !== 0) return
      repeated = false
      node.setPointerCapture(event.pointerId)
      const tick = () => {
        if (!node.isConnected || node.disabled || !node.hasPointerCapture(event.pointerId)) return
        repeated = true
        step(up)
        timer = setTimeout(tick, 85)
      }
      timer = setTimeout(tick, 400)
    }
    node.onlostpointercapture = node.onpointercancel = node.onpointerup = () => clearTimeout(timer)
    return node
  }
  const minus = arrow(false), plus = arrow(true)
  const box = element('div', 'number-box', minus, field, plus)
  box.dir = 'ltr'
  const row = element('div', 'number-field', box, unit, hint)
  field.oninput = () => changed()
  field.onblur = () => {
    const n = value()
    if (n != null) set(n)
  }
  field.onkeydown = event => {
    if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
    event.preventDefault()
    event.stopPropagation()
    step(event.key === 'ArrowUp')
  }
  function update(next, error, disabled = false) {
    rule = next
    field.disabled = disabled || !rule
    field.inputMode = rule?.memory ? 'decimal' : 'numeric'
    const n = value()
    minus.disabled = field.disabled || stepAmount(rule, n, false) == null
    plus.disabled = field.disabled || stepAmount(rule, n, true) == null
    const empty = rule?.optional && field.value === ''
    const bad = !!rule && (n == null && !empty || !!error)
    const warning = n != null && rule.free != null && n - rule.min > rule.free
    attr(field, 'aria-invalid', bad)
    row.classList.toggle('bad', bad)
    row.classList.toggle('warn', warning && !bad)
    const gb = tr('unit.gb').replace('{count}', '').trim()
    text(unit, rule ? rule.disk || rule.memory ? gb : tr('sizes.cores') : '')
    const key = !rule ? '' : rule.disk && rule.min > rule.max ? 'edit.limit'
      : bad ? 'sizes.range'
      : rule.disk && rule.service ? rule.free == null ? 'edit.shrink' : warning ? 'sizes.exceeds' : 'sizes.free'
      : rule.disk && rule.original != null ? 'sizes.grow' : 'sizes.max'
    const message = error || (key && tr(key)
      .replace('{max}', displayAmount(rule, rule.max, words.lang))
      .replace('{min}', displayAmount(rule, rule.min, words.lang))
      .replace('{free}', tr('unit.gb').replace('{count}', rule.free)))
    text(hint, message)
    hint.title = message
    return n
  }
  return { row, field, value, set, update }
}

export function sizeFields(changed, service = false) {
  const fields = ['field.cpu','field.memory','field.disk'].map(key => amountField(tr(key), changed))
  const group = element('div', 'size-choices')
  attr(group, 'role', 'group')
  attr(group, 'aria-label', tr('sandbox.size'))
  const buttons = ['guide.light', 'guide.medium', 'guide.large', 'sizes.extra'].map((key, i) => {
    const cpu = presetCpu(i, service)
    const node = button('', () => {
      fields[0].set(cpu)
      fields[1].set(cpu * 2048)
      changed()
    })
    node.type = 'button'
    node.append(element('b', '', tr(key)), element('small', '', cpu + ' ' + tr('field.cpu') + ' · ' + tr('unit.gb').replace('{count}', cpu * 2)))
    node.onkeydown = event => {
      const delta = { ArrowLeft:-1, ArrowRight:1, ArrowUp:-1, ArrowDown:1 }[event.key]
      if (!delta) return
      event.preventDefault()
      event.stopPropagation()
      for (let j = 1; j <= 4; j++) {
        const to = buttons[(i + j * delta + 4) % 4]
        if (!to.disabled) { to.click(); to.focus(); break }
      }
    }
    group.append(node)
    return node
  })
  function reset(rules, values) {
    fields.forEach((field, i) => {
      field.update(rules[i])
      field.set(values[i])
    })
  }
  function update(rules, error, disabled = false) {
    const values = fields.map((field, i) => field.update(rules?.[i], i === 1 ? error : '', disabled))
    const match = selectedSize(values[0], values[1], service)
    buttons.forEach((node, i) => {
      const tooBig = rules && !fitsSize(i, rules, service)
      node.disabled = disabled || !rules || !!tooBig
      node.title = tooBig ? tr('edit.limit') : ''
      attr(node, 'aria-pressed', match === i)
    })
    return values
  }
  return { fields, group, reset, update }
}
