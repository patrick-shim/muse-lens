// Drawn people and things for the pictures of the screens. Never a real person or account.
let UID=0;
const HAIR=[['black','#1d1a22','#3b3543'],['dark brown','#38221c','#6b4334'],['chestnut','#6a3a22','#a9683f'],['ash blonde','#b79a72','#e6cfa4'],['burgundy','#5a1a2c','#93324b']];
const SKIN=[['#f3cdb4','#d99c80'],['#eabd9c','#c98a68'],['#f7d9c6','#e0aa92'],['#d9a27c','#a96d4b']];
const TOP=[['white linen shirt','#f6f3ee','#cfcbd2'],['red knit sweater','#d83a3f','#8f1c30'],['black blazer','#2a2a36','#101018'],['blue denim jacket','#4d74a8','#2a4470'],['yellow summer dress','#f3bf3d','#c98320'],['olive trench coat','#7c8159','#4b5036'],['pink cardigan','#ef9db4','#c2607f'],['teal silk blouse','#2b9a96','#12605f']];
const BG=[
 ['by a tall window, soft morning light',(i)=>`<rect width="300" height="400" fill="url(#g${i})"/><g filter="url(#b${i})"><rect x="26" y="-10" width="104" height="290" fill="#fff8e8" opacity=".9"/><rect x="146" y="-10" width="104" height="290" fill="#fff3da" opacity=".85"/><rect x="26" y="120" width="230" height="7" fill="#b7a48c"/></g>`,'#d9c8b2','#8d7868'],
 ['on a beach at sunset, warm backlight',(i)=>`<rect width="300" height="400" fill="url(#g${i})"/><g filter="url(#b${i})"><circle cx="226" cy="150" r="40" fill="#fff0c4"/><rect y="214" width="300" height="70" fill="#a4577a" opacity=".75"/><rect y="280" width="300" height="130" fill="#7e4a52"/><rect x="196" y="216" width="62" height="60" fill="#ffd796" opacity=".6"/></g>`,'#ff9a6b','#f7c58c'],
 ['on a city street at night, bokeh lights',(i,r)=>`<rect width="300" height="400" fill="url(#g${i})"/><g filter="url(#s${i})">${Array.from({length:22},()=>`<circle cx="${r()*300}" cy="${r()*260}" r="${8+r()*20}" fill="${['#ffb545','#ff5c8a','#5aa7ff','#ffe3a0','#b06bff'][r()*5|0]}" opacity="${.25+r()*.5}"/>`).join('')}</g>`,'#1b2350','#3a2148'],
 ['in a garden, dappled light',(i,r)=>`<rect width="300" height="400" fill="url(#g${i})"/><g filter="url(#b${i})">${Array.from({length:34},()=>`<ellipse cx="${r()*300}" cy="${r()*400}" rx="${10+r()*34}" ry="${8+r()*18}" transform="rotate(${r()*90} 150 200)" fill="${['#8fbf6a','#4f8a4e','#cfe08a','#2f6844','#f4e9a0'][r()*5|0]}" opacity=".7"/>`).join('')}</g>`,'#a9cf86','#3d7350'],
 ['against a coral wall, hard diagonal shadow',(i)=>`<rect width="300" height="400" fill="url(#g${i})"/><path d="M0 0H190L20 400H0Z" fill="#7e2440" opacity=".38"/>`,'#ff8a72','#ee6a63'],
 ['studio portrait, seamless blue backdrop',(i)=>`<rect width="300" height="400" fill="url(#g${i})"/><circle cx="150" cy="150" r="150" fill="#d9ecff" opacity=".5" filter="url(#b2${i})"/>`,'#7fb2ea','#3d6fc0'],
 ['studio portrait, lilac backdrop, rim light',(i)=>`<rect width="300" height="400" fill="url(#g${i})"/><circle cx="210" cy="130" r="120" fill="#ffe1f4" opacity=".55" filter="url(#b2${i})"/>`,'#c5a6ee','#7d5bc0'],
 ['in a cafe, warm interior light',(i,r)=>`<rect width="300" height="400" fill="url(#g${i})"/><g filter="url(#b${i})"><rect x="0" y="250" width="300" height="24" fill="#4a2a1c"/>${[40,110,190,260].map(x=>`<circle cx="${x}" cy="${50+r()*30}" r="17" fill="#ffe2a4"/><rect x="${x-22}" y="${150+r()*20}" width="40" height="90" rx="6" fill="${['#c97b43','#8b4a2e','#e0b070','#5d6b52'][r()*4|0]}"/>`).join('')}</g>`,'#a8683e','#5b3324']];
const STY=['long hair','bob haircut','hair in a bun','short hair','long wavy hair'];
function rng(s){let a=(s*2654435761)>>>0;return()=>{a=(a+0x6D2B79F5)|0;let t=Math.imul(a^a>>>15,1|a);t=t+Math.imul(t^t>>>7,61|t)^t;return((t^t>>>14)>>>0)/4294967296}}
function spec(s,o={}){const r=rng(s*7919+131);r();r();const h=o.hair??(r()*5|0),k=o.skin??(r()*4|0),t=o.top??(r()*8|0),b=o.bg??(r()*8|0),y=o.style??(r()*5|0);
 return{h,k,t,b,y,r,dx:o.dx??(r()*50-25),sc:o.sc??(.98+r()*.42),tilt:o.tilt??(r()*14-7),ar:[.75,.8,1,.75,.8,1.33][r()*6|0],cap:`woman with ${HAIR[h][0]} ${STY[y]}, wearing a ${TOP[t][0]}, ${BG[b][0]}`}}
function portrait(s,o={}){const p=spec(s,o),i='p'+(UID++),H=HAIR[p.h],S=SKIN[p.k],T=TOP[p.t],B=BG[p.b],r=p.r;
 const back=[`<path d="M98 140C92 70 208 70 202 140C208 200 214 262 204 306C176 322 124 322 96 306C86 262 92 200 98 140Z"/>`,
 `<path d="M94 146C86 68 214 68 206 146C210 178 208 206 200 216C180 224 120 224 100 216C92 206 90 178 94 146Z"/>`,
 `<circle cx="150" cy="74" r="25"/><path d="M103 146C96 78 204 78 197 146C196 166 104 166 103 146Z"/>`,
 `<path d="M101 146C94 74 206 74 199 146C200 172 192 184 186 186H114C108 184 100 172 101 146Z"/>`,
 `<path d="M98 140C84 66 216 66 202 140C218 170 196 196 214 226C228 256 204 280 212 312C176 330 124 330 88 312C96 280 72 256 86 226C104 196 82 170 98 140Z"/>`][p.y];
 const front=[`<path d="M104 150C98 84 154 82 156 84C200 84 204 120 196 152C190 126 176 110 154 100C140 122 114 124 104 150Z"/>`,
 `<path d="M104 146C98 82 202 82 196 146C194 134 190 126 186 122C160 128 132 128 114 122C108 128 106 136 104 146Z"/>`,
 `<path d="M105 142C100 84 200 84 195 142C188 116 172 106 150 106C128 106 112 116 105 142Z"/>`,
 `<path d="M104 142C94 80 170 74 190 96C204 112 198 132 195 148C190 124 178 116 158 118C136 120 116 116 104 142Z"/>`,
 `<path d="M104 156C96 86 148 84 150 88C152 84 204 86 196 156C194 126 172 116 150 98C128 116 106 126 104 156Z"/>`][p.y];
 const body={3:`<path d="M150 240L118 262L150 330L182 262Z" fill="#fff" opacity=".55"/>`,2:`<path d="M124 244L150 340L176 244Z" fill="#f4f1f4"/>`,0:`<path d="M126 242L150 286L174 242" fill="none" stroke="${T[2]}" stroke-width="5"/><path d="M150 286V410" stroke="${T[2]}" stroke-width="3"/>`,5:`<path d="M122 244L144 330L150 410M178 244L156 330" fill="none" stroke="${T[2]}" stroke-width="6"/>`}[p.t]||`<path d="M120 246C134 274 166 274 180 246" fill="none" stroke="${T[2]}" stroke-width="6" opacity=".7"/>`;
 return `<svg class="ph" viewBox="${o.crop?'62 60 176 176':'0 0 300 400'}" preserveAspectRatio="xMidYMin slice"><defs>
 <linearGradient id="g${i}" x2=".3" y2="1"><stop stop-color="${B[2]}"/><stop offset="1" stop-color="${B[3]}"/></linearGradient>
 <linearGradient id="h${i}" x1="0" x2="1" y2=".6"><stop stop-color="${H[1]}"/><stop offset=".7" stop-color="${H[1]}"/><stop offset="1" stop-color="${H[2]}"/></linearGradient>
 <linearGradient id="k${i}" x1="1" x2="0" y2=".5"><stop stop-color="${S[0]}"/><stop offset="1" stop-color="${S[1]}"/></linearGradient>
 <linearGradient id="t${i}" x1="1" x2="0" y2=".8"><stop stop-color="${T[1]}"/><stop offset="1" stop-color="${T[2]}"/></linearGradient>
 <filter id="b${i}" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="7"/></filter><filter id="b2${i}" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="34"/></filter><filter id="s${i}"><feGaussianBlur stdDeviation="2.4"/></filter></defs>
 ${B[1](i,r)}
 <g transform="translate(${150+p.dx} 400) scale(${p.sc}) translate(-150 -400)">
 <g transform="rotate(${p.tilt} 150 220)" fill="url(#h${i})">${back}</g>
 <path d="M40 410C42 296 74 262 126 246H174C226 262 258 296 260 410Z" fill="url(#t${i})"/>${body}
 <path d="M130 196H170V240C170 262 130 262 130 240Z" fill="${S[1]}"/>
 <g transform="rotate(${p.tilt} 150 220)"><path d="M106 142C104 92 196 92 194 142C194 184 172 214 150 214C128 214 106 184 106 142Z" fill="url(#k${i})"/>
 <g fill="none" stroke="${H[1]}" stroke-linecap="round" stroke-width="3"><path d="M122 153q9 6 18 0M161 153q9 6 18 0"/><path d="M121 138q9-6 19-1M160 137q10-5 19 1" stroke-width="2.4" opacity=".7"/></g>
 <path d="M151 158q5 11-2 14" fill="none" stroke="${S[1]}" stroke-width="2.6" stroke-linecap="round"/><path d="M139 187q6-4 11-1q6-3 11 1q-11 10-22 0Z" fill="#c2435a"/>
 <g fill="url(#h${i})">${front}</g></g></g></svg>`}
function thing(s){const i='t'+(UID++),k=s%3;const d=[
 `<rect width="300" height="400" fill="#d7b48c"/><rect y="250" width="300" height="150" fill="#8a5a3a"/><ellipse cx="150" cy="292" rx="96" ry="22" fill="#f4efe8"/><path d="M96 190H204V240C204 292 96 292 96 240Z" fill="#fff"/><ellipse cx="150" cy="191" rx="54" ry="15" fill="#6b3d22"/><path d="M204 204c40-6 40 48-4 46" fill="none" stroke="#fff" stroke-width="11"/>`,
 `<rect width="300" height="400" fill="#9fd0ee"/><path d="M-10 270L90 120L160 220L220 150L320 290V410H-10Z" fill="#5c7fa6"/><path d="M-10 320C80 270 200 330 320 290V410H-10Z" fill="#3f7a55"/><circle cx="228" cy="84" r="26" fill="#fff3c2"/>`,
 `<rect width="300" height="400" fill="#f0c5a8"/><path d="M60 400V130H160V400Z" fill="#b8674e"/><path d="M160 400V70H262V400Z" fill="#e7e0dc"/>${[0,1,2,3,4].map(y=>[0,1].map(x=>`<rect x="${178+x*36}" y="${96+y*56}" width="22" height="34" fill="#6d8fae"/><rect x="${76+x*38}" y="${156+y*50}" width="22" height="28" fill="#f3cf9b"/>`).join('')).join('')}`][k];
 return `<svg class="ph" viewBox="0 0 300 400" preserveAspectRatio="xMidYMid slice">${d}</svg>`}
const uri = (svg) => `data:image/svg+xml,${encodeURIComponent(svg.replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="400" '))}`;
export const person = (seed, options) => uri(portrait(seed, options));
export const object = (seed) => uri(thing(seed));
