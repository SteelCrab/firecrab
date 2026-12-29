// The service accepts MiB. The editor shows GB, rounded to one decimal place.
const separator = lang => lang === 'ar' ? '٫' :
  ['de','es','fr','id','it','pl','pt-BR','ru','tr','vi'].includes(lang) ? ',' : '.'

export function displayAmount(rule, n, lang) {
  if (!rule.memory) return String(n)
  return String(Math.round(n * 10 / 1024) / 10).replace('.', separator(lang))
}

function digit(c) {
  for (const zero of '٠۰०০๐０') {
    const d = c.codePointAt(0) - zero.codePointAt(0)
    if (d >= 0 && d < 10) return String(d)
  }
  return c
}

export function readAmount(rule, text, lang, exact) {
  const valid = n => n === rule.original || (n >= rule.min && n <= rule.max)
  const raw = text.trim()
  if (exact != null && raw === displayAmount(rule, exact, lang)) return valid(exact) ? exact : null
  const str = raw.replace(/[^0-9]/gu, digit).replace(separator(lang), '.')
  if (!(/^\d+$/.test(str) || rule.memory && /^\d*\.\d+$/.test(str))) return null
  const [whole, part = ''] = str.split('.')
  let n = Number(whole)
  if (rule.memory) {
    const step = rule.service ? 1 : 128
    const fraction = part.slice(0, 11), scale = 10 ** fraction.length
    if (rule.service) {
      const mib = Number(fraction) * 1024
      const room = Math.min(rule.max - n * 1024, 1024) * scale
      const remainder = /[1-9]/.test(part.slice(11))
      const tenths = Math.round(rule.max * 10 / 1024)
      if (mib > room && !remainder && n === Math.floor(tenths / 10) &&
          Number(fraction) * 10 === (tenths % 10) * scale) return valid(rule.max) ? rule.max : null
      if (mib > room || (mib === room && remainder) ||
          (n === 0 && mib < rule.min * scale)) return null
    }
    n = n * 1024 + step * Math.floor((Number(fraction) * (1024 / step) + Math.floor(scale / 2)) / scale)
  }
  return n <= 4294967295 && valid(n) ? n : null
}

export function stepAmount(rule, value, up) {
  if (value == null) return null
  const step = rule.memory ? (value < 1024 || value === 1024 && !up ? 128 : 1024)
    : rule.service && rule.disk ? 16 : 1
  const n = up ? Math.min(rule.max, (Math.floor(value / step) + 1) * step)
    : Math.min(rule.max, Math.max(rule.min, Math.floor((value - 1) / step) * step))
  return n >= rule.min && (up ? n > value : n < value) ? n : null
}

export const presetCpu = (i, service) => (service ? 2 : 1) << i
export function selectedSize(cpu, ram, service) {
  return [0,1,2,3].findIndex(i => presetCpu(i, service) === cpu && ram === cpu * 2048)
}
export function fitsSize(i, rules, service) {
  const cpu = presetCpu(i, service)
  return cpu <= rules[0].max && cpu * 2048 <= rules[1].max
}
