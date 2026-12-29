import { Film } from './scene.js'
import { button, foldFilm, seenFilm, state, words } from './app.js'

class SceneCard extends HTMLElement {
  connectedCallback() {
    const { scenes, labels } = words.films
    const key = 'scene.' + this.key
    if (this.key === 'podbag') {
      this.fold(key, true)
      this.stop = Film.card(this, [scenes.podbag], labels, {
        trigger: this.trigger, open: false, fold: this.fold, title: this.trigger.textContent,
      })
      return
    }
    this.stop = Film.card(this, [scenes[this.key]], labels, {
      open: !state.folded_films.includes(key) && (!state.seen_films.includes(key) || state.open_films.includes(key)),
      trigger: this.trigger,
      seen: seenFilm,
      fold: foldFilm,
    })
  }

  disconnectedCallback() {
    this.stop?.()
  }
}

customElements.define('scene-card', SceneCard)

export function playButton(head) {
  const trigger = button('▷', () => {}, 'icon film-open')
  trigger.hidden = true
  head.append(trigger)
  return trigger
}

export function scene(key, head) {
  if (!words.films.scenes[key]) return document.createDocumentFragment()
  const card = document.createElement('scene-card')
  card.key = key
  card.trigger = playButton(head)
  return card
}
