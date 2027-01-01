// The rules the presentation depends on, for all three scenarios.
const S=require('./sim.js'),A=require('assert');
for(const sc of ['fire','quake','flood']){
 const run=(s,n)=>{for(let i=0;i<n;i++)S.step(s)};
 const s=S.create(sc);run(s,40);const before=S.stats(s);for(const p of S.suggest(s,'case',3))S.place(s,'case',p.x,p.y);run(s,16);
 const after=S.stats(s);A(after.unit>.15,sc+" units help "+after.unit);
 S.warn(s);run(s,8);A(S.stats(s).warned>S.stats(s).base,sc+' alert reaches more');
 const c=s.units.filter(u=>u.sat);c.slice(0,-1).forEach(u=>u.sat=false);S.relink(s);run(s,10);
 const n=S.suggest(s,'case',1)[0];const u=n&&S.place(s,'case',n.x,n.y,true);if(u){u.sat=false;S.relink(s)}const before2=u&&s.route.has(u);
 const r=S.suggestRelay(s);if(r)S.place(s,'relay',r.x,r.y,true);run(s,10);
 console.log(sc,'cov',before.tower.toFixed(2),'->',(after.tower+after.unit).toFixed(2),'4th linked before relay',before2,'after',u&&s.route.has(u),'units',s.units.map(u=>u.mode).join());
 run(s,40);const e=S.stats(s);console.log('  ',JSON.stringify(e));A(s.units.every(u=>S.live(u)));
 // nothing gets stuck: with every unit on a satellite, all held reports arrive
 s.units.forEach(u=>{if(u.type!=='relay')u.sat=true});S.relink(s);const made=s.sos.made;run(s,12);const z=s.people.filter(p=>p.sos===2&&!s.packets.some(k=>k.p===p)).length;A(z===0,sc+' stuck '+z);
 A(s.people.filter(p=>p.sos).length===s.sos.made&&s.people.filter(p=>p.sos===3).length===s.sos.at112);}
console.log('ok');
