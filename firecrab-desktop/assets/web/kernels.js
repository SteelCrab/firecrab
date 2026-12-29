import { act, attr, bootLog, button, element, enabled, text, visible, words } from './app.js'
import { meter } from './meter.js'

export function kernelButton(label, task, style = 'button') {
  return button(label, (_, node, clicks) => {
    if (clicks > 1) return
    act('kernel', { task: task() }, node)
  }, style)
}

export function kernelFoot() {
  const t = key => words.text[key]
  let foot
  const title = element('span')
  const detail = element('small')
  const bar = meter()
  const message = element('div', 'kernel-status', title, detail, bar)
  attr(message, 'role', 'status')
  const cancel = kernelButton(t('word.cancel'), () => ({ kind:'cancel', token:foot.token }))
  const later = kernelButton(t('kernels.later'), () => ({ kind:'accept', token:foot.token, restart:false }))
  const accept = kernelButton('', () => ({ kind:'accept', token:foot.token, restart:true }), 'button strong')
  const why = button(t('kernels.why'), () => bootLog(foot.log, true), 'button')
  const close = kernelButton(t('word.close'), () => ({ kind:'dismiss', id:foot.log ?? '' }))
  const controls = element('div', 'kernel-buttons', cancel, later, accept, why, close)
  const node = element('div', 'kernel-foot', message, controls)
  node.update = value => {
    foot = value
    visible(node, !!foot)
    if (!foot) return
    text(title, foot.meter?.text ?? foot.title)
    text(detail, foot.detail ?? '')
    visible(detail, !!foot.detail)
    bar.update(foot.meter && { ...foot.meter, fraction:foot.meter.fraction ?? 1, working:foot.meter.working || foot.meter.fraction == null })
    visible(controls, !foot.meter || foot.cancel)
    visible(cancel, foot.cancel)
    visible(later, foot.later)
    visible(accept, !!foot.accept)
    accept.classList.toggle('danger', !!foot.deleting)
    text(accept, foot.accept ?? '')
    visible(why, !!foot.log)
    visible(close, !foot.meter && !foot.accept)
    message.classList.toggle('failed', !!foot.error)
    for (const control of [cancel, later, accept, close]) enabled(control, true)
  }
  return node
}

export function kernelCard(facts, symbol) {
  let id
  const key = element('dt', '', symbol, element('span', '', words.text['kernels.name']))
  const version = element('bdi')
  const update = kernelButton('', () => ({ kind:'offer', id }), 'button kernel-offer')
  const status = element('span')
  attr(status, 'role', 'status')
  const value = element('dd', 'kernel-version', version, update, status)
  facts.append(key, value)
  const foot = kernelFoot()
  return { foot, show(vm, editing) {
    id = vm.id
    const card = !editing && vm.kernel
    visible(key, !!card)
    visible(value, !!card)
    foot.update(card?.foot)
    if (!card) return
    text(version, card.version)
    visible(update, !!card.update)
    text(update, card.update ?? '')
    enabled(update, true)
    text(status, card.pending ? '→ ' + card.pending : card.updated ? '✓ ' + words.text['kernels.updated'] : '')
    status.classList.toggle('updated', !!card.updated)
  } }
}
