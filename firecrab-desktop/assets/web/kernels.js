import { act, attr, bootLog, button, element, enabled, text, visible, words } from './app.js'
import { meter } from './meter.js'

export const kernelIcon = 'M12 2.5 3.75 7.25v9.5L12 21.5l8.25-4.75v-9.5ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z'

let offer

export function kernelButton(label, task, style = 'button') {
  return button(label, (byKey, node, clicks) => {
    if (clicks > 1) return
    const action = task()
    if (action.kind === 'offer') offer = { id:action.id, node, byKey }
    act('kernel', { task: action }, node)
  }, style)
}

export function kernelFoot() {
  const t = key => words.text[key]
  let foot, origin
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
  node.update = (value, id, fallback) => {
    if (origin && !value?.accept && !value?.meter) {
      const { node:source, byKey } = origin
      origin = null
      // A container notice can keep its button while its group is hidden.
      queueMicrotask(() => {
        if (node.isConnected === false) return
        const shown = source.isConnected !== false && !source.hidden && !source.closest?.('[hidden]')
        if (shown) enabled(source, true)
        if (byKey) (shown ? source : fallback)?.focus()
      })
    }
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
    if (offer && offer.id === id && (foot.accept || foot.meter)) {
      origin = offer
      offer = null
      if (foot.accept && origin.byKey) cancel.focus()
    }
  }
  return node
}

export function kernelCard(facts, symbol, terminal) {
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
    foot.update(card?.foot, id, terminal)
    if (!card) return
    text(version, card.version)
    visible(update, !!card.update)
    text(update, card.update ?? '')
    enabled(update, true)
    text(status, card.pending ? '→ ' + card.pending : card.updated ? '✓ ' + words.text['kernels.updated'] : '')
    status.classList.toggle('updated', !!card.updated)
  } }
}
