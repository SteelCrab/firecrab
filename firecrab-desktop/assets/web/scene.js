export function mixedLabels(value) {
  if (typeof value !== 'string' || !value.includes(' · ') || !/\p{Script=Arabic}/u.test(value)) return value
  return value.split('\n').map(line =>
    /[a-z0-9]/i.test(line) && /\p{Script=Arabic}/u.test(line) && !line.includes('\u2068') && line.includes(' · ')
      ? line.split(' · ').map(part => '\u2068' + part + '\u2069').join(' · ')
      : line
  ).join('\n')
}

export const Film = (() => {
  const clamp = x => Math.min(1,Math.max(0,x))
  const len = (a,b) => Math.abs(a[0]-b[0])+Math.abs(a[1]-b[1])
  const length = q => q.slice(1).reduce((n,b,i)=>n+len(q[i],b),0)

  function at(scene,time,groups=null) {
    const t = Number.isNaN(time) ? 0 : Math.max(0,Math.min(time,scene.length))
    function n(v) {
      if (v==null || typeof v==='number') return v
      if (v.sum) return n(v.sum[0])+n(v.sum[1])
      if (v.product) return n(v.product[0])*n(v.product[1])
      if (v.hop) {
        const [a,b,h]=v.hop
        return t<a || t>b ? 0 : -h*Math.abs(Math.sin((t-a)*Math.PI*1.8))
      }
      if (v.along) {
        const [q,p,i]=v.along
        let d=length(q)*clamp(n(p))
        for (let j=1;j<q.length;j++) {
          const a=q[j-1],b=q[j],l=len(a,b)
          if (l && d<=l) return a[i]+(b[i]-a[i])*d/l
          d-=l
        }
        return q.at(-1)?.[i] || 0
      }
      const k=v.keys
      let i=0
      while (i<k.length && t>=k[i][0]) i++
      if (!i) return k[0]?.[1] || 0
      const [a,x,e]=k[i-1]
      if (i===k.length) return x
      const [b,y]=k[i],p=(t-a)/(b-a)
      const z=e==='linear'?p:e==='out'?1-(1-p)**4:p<.5?8*p**4:1-(-2*p+2)**4/2
      return x+(y-x)*z
    }
    const out=[]
    function draw(parts,ox,oy,k,o) {
      for (const v of parts) {
        const a=clamp(n(v.opacity))
        if (a<=.003) continue
        const x=ox+k*n(v.x),y=oy+k*n(v.y),scale=k*n(v.scale),opacity=o*a
        if (v.parts) {
          const i=out.length
          draw(v.parts,x,y,scale,opacity)
          if (groups && a<1 && i<out.length) (groups[i]??=[]).unshift([out.length-i,a])
          continue
        }
        const s={...v,x,y,scale,opacity}
        for (const f of ['w','h','width','radius','round','room','size'])
          if (f in s) s[f]=Math.max(0,n(s[f]))*scale
        if (s.points) {
          s.part=clamp(n(s.part))
          if (!s.part) continue
          s.points=s.points.map(([u,v])=>[x+n(u)*scale,y+n(v)*scale])
        }
        if (s.type==='text') for (const f of ['letters','caret','number']) s[f]=n(s[f])
        if (s.type==='logo') s.lit=clamp(n(s.lit))
        out.push(s)
      }
    }
    draw(scene.parts,0,0,1,1)
    return out
  }
  const segments=new Intl.Segmenter(undefined,{granularity:'grapheme'})
  const chars=s=>Array.from(segments.segment(s),v=>v.segment)
  const colour=c=>c==='none'?c:'var(--'+c+')'
  function label(s,words) {
    let val=words[s.value]??s.value
    if (s.number!=null) {
      const m=Math.floor(s.number*6)*10
      const z=i=>String(i).padStart(2,'0')
      let n=s.format==='clock'?z(Math.floor(m/60)%24)+':'+z(m%60):
        s.format==='floor'?Math.floor(s.number):Math.round(s.number)
      val=val.replace('{count}',n)
    }
    if (s.letters!=null) {
      const part=chars(val).slice(0,s.letters).join('')
      val=part+(s.caret>.5 && part!==val?'|':'')
    }
    return val
  }
  function make(parent,tag,props) {
    const el=document.createElementNS('http://www.w3.org/2000/svg',tag)
    for (let k in props) el.setAttribute(k,props[k])
    parent.append(el)
    return el
  }
  function draw(svg,scene,t,words) {
    const ai=scene.key.includes('/'),root=document.createDocumentFragment()
    const groups=[],layers=[],labels=[]
    let parent=root,opacity=1
    at(scene,t,groups).forEach((v,i)=>{
      for (const [count,a] of groups[i]||[]) {
        layers.push([i+count,parent,opacity])
        parent=make(parent,'g',{opacity:a.toFixed(3)})
        opacity*=a
      }
      const {x,y,scale,w,h,name,stroke,size}=v
      const a=v.opacity/opacity
      const edge={fill:colour(v.fill),stroke:colour(v.edge),'stroke-width':v.width}
      const col=colour(v.colour)
      const use=(id,x,y,w,h,p)=>make(parent,'use',{x,y,width:w,height:h,href:'#film-'+id,opacity:a,...p})
      if (v.type==='rect') make(parent,'rect',{x,y,width:w,height:h,rx:v.round,...edge,'stroke-dasharray':v.dashed||'none',opacity:a})
      if (v.type==='dot') make(parent,'circle',{cx:x,cy:y,r:v.radius,...edge,opacity:a})
      if (v.type==='line') {
        const l=length(v.points)
        const dash=v.part===1 && v.dashed || (l*v.part).toFixed(1)+' '+(l+9)
        make(parent,'path',{d:'M'+v.points.join('L'),stroke:col,fill:'none','stroke-width':v.width,'stroke-dasharray':dash,opacity:a})
      }
      if (v.type==='text') {
        const el=make(parent,'text',{x,y,fill:col,class:v.style,'text-anchor':v.align,opacity:a})
        el.textContent=mixedLabels(label(v,words))
        labels.push([el,v])
      }
      if (v.type==='crab') use('crab',x-size/2,y-size/2,size,size,{})
      if (v.type==='logo') {
        if(v.lit<1)use(name,x,y,size,size,{fill:'currentColor',color:colour('faint')})
        if(v.lit>0)use(name,x,y,size,size,{fill:'currentColor',color:col,opacity:a*v.lit})
      }
      if (v.type==='sign') {
        let id=name,fill=edge.fill,c=col
        if (name==='pointer'||name==='arrow') { fill=col;c=colour('page') }
        if (name==='sidebar'||name.startsWith('top')) c='none'
        if (name.startsWith('top')) id+='-'+Math.round(h/scale)
        if (name==='cylinder') id+=Math.round(w/scale)
        if (ai && (name==='box'||name==='globe')) id='ai-'+name
        use(id,x,y,w,h,{fill,stroke:c,'stroke-width':stroke})
      }
      while (layers.length&&layers.at(-1)[0]===i+1) [,parent,opacity]=layers.pop()
    })
    svg.replaceChildren(root)
    const k=svg.getBoundingClientRect().width/600
    if (!k) return
    const sizes={h:16,s:11,t:10.5,t2:10.5,tiny:10,m:11.5,m2:10.5}
    const metrics=labels.map(([el,v])=>[el,v,el.getComputedTextLength()])
    for (const [el,v,width] of metrics) {
      const size=sizes[v.style]||12.5
      const minimum=Math.max(9.5/(size*k),v.scale*.85)
      const scale=Math.max(minimum,Math.min(v.scale,v.room/(width||1)))
      if(scale!==1)el.style.fontSize=size*scale+'px'
      if(scale===1 && width<=v.room)continue
      if(scale>minimum && el.getComputedTextLength()>v.room)el.style.fontSize=size*minimum+'px'
      const str=chars(el.textContent.replace(/[\u2068\u2069]/g,''))
      while(str.length&&el.getComputedTextLength()>v.room){str.pop();el.textContent=mixedLabels(str.join('')+'…')}
      if(el.getComputedTextLength()>v.room)el.textContent=''
    }
  }
  function card(root,scenes,words,{open=true,use=false,seen=()=>{},fold=()=>{},trigger,title}={}) {
    const calm=matchMedia('(prefers-reduced-motion: reduce)')
    const events=new AbortController(),signal=events.signal
    const key='scene.'+scenes[0].key.split('/').at(-1)
    let scene,svg,caption,bars,steps,pause,foot,held=false,which=0,visible=false,wide,side
    let elapsed=0,last=null,frame=0,reported=false
    const txt=k=>words['scene.card.'+k]
    function element(parent,tag,cls,text=''){
      const el=document.createElement(tag)
      el.className=cls
      el.textContent=text
      parent.append(el)
      return el
    }
    function button(parent,title,text,fn){
      const el=element(parent,'button','',text)
      el.type='button'
      el.title=title
      el.setAttribute('aria-label',title)
      el.onclick=fn
      return el
    }
    function cancel() {
      cancelAnimationFrame(frame)
      last=null
      frame=0
    }
    function next(i) {return scene.steps[i+1]?.[0]??scene.length}
    function paint(announce=false){
      if (!open || !visible || document.hidden || !root.isConnected) return
      const current=scene.steps.findLastIndex(([a])=>elapsed>=a)
      const done=elapsed>=scene.length
      if (!reported && (!wide || done || calm.matches && current===scene.steps.length-1)) {
        reported=true
        seen(key)
      }
      pause.hidden=!wide || calm.matches || done
      const title=txt(held?'play':'pause')
      if (pause.title!==title) {
        pause.textContent=held?'▶':'Ⅱ'
        pause.title=title
        pause.setAttribute('aria-label',title)
      }
      if (!wide) return
      if (calm.matches) elapsed=next(current)-.03
      draw(svg,scene,elapsed,words)
      const live=announce?'polite':'off'
      if (caption.getAttribute('aria-live')!==live)caption.setAttribute('aria-live',live)
      if(which!==current){
        which=current
        caption.textContent=words[scene.steps[which][1]]
        caption.title=caption.textContent
      }
      bars.forEach((bar,i)=>{
        const a=scene.steps[i][0]
        const p=calm.matches?Number(i<=which):clamp((elapsed-a)/(next(i)-a))
        bar.style.setProperty('--progress',p*100+'%')
        bar.setAttribute('aria-current',String(i===which))
      })
      if(!held && !calm.matches && !done && !frame)frame=requestAnimationFrame(tick)
    }
    function tick(now) {
      frame=0
      if(last!=null && now-last<=1000)elapsed=Math.min(scene.length,elapsed+clamp((now-last)/250)*.25)
      last=now
      paint()
    }
    function seek(i,announce=true){
      cancel()
      held=false
      which=-1
      elapsed=scene.steps[i][0]
      paint(announce)
    }
    function toggle(){
      const focused=root.contains(document.activeElement) || document.activeElement===trigger
      open=!open
      fold(key,!open)
      const target=build()
      if(focused)target.focus({preventScroll:true})
      if(open)root.scrollIntoView({block:'nearest'})
    }
    function build(){
      cancel()
      root.replaceChildren()
      const name=title||txt(scenes.length>1?'both':'structure')
      trigger.hidden=open&&!title
      trigger.title=name
      trigger.setAttribute('aria-label',name)
      root.hidden=!open
      if(!open)return trigger
      svg=make(root,'svg',{viewBox:'0 0 600 290',role:'img'})
      const list=element(root,'ol','')
      foot=element(root,'div','film-foot')
      const captions=element(foot,'div','film-captions')
      const tabs=[]
      if(scenes.length>1){
        const row=element(foot,'div','film-tabs')
        for(const [i,title] of [txt('structure'),txt('usage')].entries()){
          tabs.push(button(row,title,title,()=>{if(use!==!!i){use=!!i;select()}}))
        }
      }
      const tools=element(foot,'div','film-tools')
      pause=button(tools,txt('pause'),'Ⅱ',()=>{held=!held;refresh()})
      button(tools,txt('again'),'↻',()=>seek(0))
      const close=button(tools,txt('fold'),'×',toggle)
      steps=element(root,'div','film-bars')
      function select(){
        scene=scenes[Number(use)]||scenes[0]
        tabs.forEach((tab,i)=>tab.setAttribute('aria-pressed',String(use===!!i)))
        svg.setAttribute('aria-label',scene.steps.map(s=>words[s[1]]).join(' '))
        list.replaceChildren()
        captions.replaceChildren()
        steps.replaceChildren()
        caption=element(captions,'p','')
        bars=scene.steps.map(([_,key],i)=>{
          element(list,'li','',words[key])
          element(captions,'span','',words[key]).setAttribute('aria-hidden','true')
          const row=button(steps,txt('step').replace('{count}',i+1)+' · '+words[key],'',()=>seek(i))
          element(row,'span','',i+1+'.')
          element(row,'span','',words[key])
          return row
        })
        seek(0,false)
        resize()
      }
      select()
      return close
    }
    root.classList.add('film','film-card')
    root.classList.toggle('ai',scenes[0].key.includes('/'))
    function refresh(){cancel();paint()}
    const view=new IntersectionObserver(entries=>{visible=entries.at(-1).isIntersecting;refresh()})
    function resize(){
      const w=root.getBoundingClientRect().width
      wide=w>=(wide?500:520)
      side=w>=(side?860:880)
      root.classList.toggle('compact',!wide)
      root.classList.toggle('side',side)
      if(open && wide && steps){
        svg.style.maxWidth=side?'':Math.min(600,(332-foot.offsetHeight)*600/290)+'px'
        steps.style.minHeight=''
        if(side){
          steps.className='film-bars measure'
          if(steps.offsetHeight>275.5-32*scenes.length){
            steps.classList.add('short')
            steps.style.minHeight=Math.max(...bars.map(b=>b.offsetHeight))+23*(bars.length-1)+'px'
          }
          steps.classList.remove('measure')
        }
      }
      refresh()
    }
    trigger.addEventListener('click',toggle,{signal})
    const size=new ResizeObserver(resize)
    root.replaceChildren()
    resize()
    view.observe(root)
    size.observe(root)
    document.addEventListener('visibilitychange',refresh,{signal})
    calm.addEventListener('change',refresh,{signal})
    build()
    return ()=>{cancel();view.disconnect();size.disconnect();events.abort()}
  }
  return {at,draw,card}
})()
