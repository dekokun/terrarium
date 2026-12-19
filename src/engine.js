// Dependency-free, DOM-free, operandless virtual organisms.
export const OPS = Object.freeze(['NOP','HARVEST0','HARVEST1','ALLOC','COPY','IF_MORE','JUMP_COPY','DIVIDE','JUMP_START','INC','DEC','IF_ZERO','MOVE','READ','WRITE','COPY_R','SEEK']);
const OBSERVERS=new WeakMap();
export function attachWorldObserver(world,observer){
  if(!(world instanceof World))throw new TypeError('world');
  if(observer!==null&&(typeof observer!=='object'||!observer))throw new TypeError('observer');
  OBSERVERS.set(world,{observer,error:null});
}
export function worldObserverHealth(world){
  const s=OBSERVERS.get(world);return {enabled:!!s?.observer,error:s?.error??null};
}
function notifyObserver(world,method,...args){
  const s=OBSERVERS.get(world);if(!s?.observer)return;
  try {s.observer[method]?.(...args);} catch(error){s.observer=null;s.error=String(error?.message??error).slice(0,512);}
}
export const ANCESTOR = Object.freeze([1,1,1,1,1,1,3,4,5,6,7,8]);
export const OBSERVATION_FEATURES=Object.freeze({survey:true});
const DEFAULTS = Object.freeze({patches:16, resourceCap:200, influx:8, harvestAmount:8,
  instructionCost:0.1, memoryCost:0.002, allocationCost:0.1, copyCost:0.05, editCost:0.2, moveCost:0.2,
  maxEnergy:160, initialEnergy:40, childEnergy:8, recycleFraction:0.5,
  maxPopulation:128, maxMemory:8192, minGenome:1, maxGenome:128,
  slice:12, maxAge:1200, mutationRate:0.01, insertionRate:0.002, deletionRate:0.002,
  historyLimit:2000, traceLimit:32, archiveLimit:512, lineageLimit:512, inoculate:true});
const clone = x => structuredClone(x);
// Rebuildable host indexes, excluded from snapshots and the virtual world's state.
const INDEX=new WeakMap();
// Only called on bounded, validated snapshot trees.
function equalTree(a,b) {
  if(a===b)return true;
  if(a===null||b===null||typeof a!=='object'||typeof b!=='object'||Array.isArray(a)!==Array.isArray(b))return false;
  const keys=Object.keys(a);return keys.length===Object.keys(b).length&&keys.every(k=>Object.hasOwn(b,k)&&equalTree(a[k],b[k]));
}
function object(x,name='object') {
  if(x===null||typeof x!=='object'||Array.isArray(x)||![Object.prototype,null].includes(Object.getPrototypeOf(x)))throw new TypeError(`invalid ${name}`);
  return x;
}
function number(x,lo,hi,integer=false,name='number') {
  if(typeof x!=='number'||!Number.isFinite(x)||x<lo||x>hi||(integer&&!Number.isSafeInteger(x)))throw new RangeError(`invalid ${name}`);
  return x;
}
const RANGES={patches:[1,8192,1],resourceCap:[0,10000],influx:[0,1000],harvestAmount:[0,1000],instructionCost:[0,100],memoryCost:[0,100],allocationCost:[0,100],copyCost:[0,100],editCost:[0,100],moveCost:[0,100],maxEnergy:[1,10000],initialEnergy:[0,10000],childEnergy:[0.01,10000],recycleFraction:[0,1],maxPopulation:[1,65536,1],maxMemory:[1,8388608,1],minGenome:[1,256,1],maxGenome:[1,256,1],slice:[1,64,1],maxAge:[1,1000000,1],mutationRate:[0,1],insertionRate:[0,1],deletionRate:[0,1],historyLimit:[0,10000,1],traceLimit:[0,64,1],archiveLimit:[1,262144,1],lineageLimit:[1,262144,1]};
function configuration(input) {
  shape(input,[],Object.keys(DEFAULTS));
  const c={...DEFAULTS,...input};
  for(const [k,[lo,hi,int]] of Object.entries(RANGES))number(c[k],lo,hi,!!int,k);
  if(typeof c.inoculate!=='boolean'||c.minGenome>c.maxGenome||c.initialEnergy>c.maxEnergy||c.childEnergy>c.maxEnergy/2||c.maxMemory<c.maxGenome||c.archiveLimit<c.maxPopulation||c.lineageLimit<c.maxPopulation||(c.inoculate&&(c.maxGenome<ANCESTOR.length||c.minGenome>ANCESTOR.length||c.maxMemory<ANCESTOR.length)))throw new RangeError('incompatible configuration');
  return c;
}
function genomeCode(code,c,empty=false) {
  array(code,c.maxGenome,empty?0:c.minGenome);
  for(let i=0;i<code.length;i++)number(code[i],0,OPS.length-1,true,'opcode');
  return code;
}
function shape(x,required,optional=[]) {
  object(x);const keys=Reflect.ownKeys(x),allowed=new Set([...required,...optional]);
  if(keys.length>allowed.size)throw new TypeError('unknown snapshot fields');
  for(const k of keys)if(typeof k!=='string'||!allowed.has(k)||!Object.hasOwn(Object.getOwnPropertyDescriptor(x,k),'value'))throw new TypeError('unknown or accessor field');
  for(const k of required)if(!Object.hasOwn(x,k))throw new TypeError(`missing ${k}`);
}
function array(x,max,min=0) {
  if(!Array.isArray(x)||x.length<min||x.length>max)throw new RangeError('array bound');
  const keys=Reflect.ownKeys(x);if(keys.length!==x.length+1)throw new TypeError('sparse or extended array');
  for(let i=0;i<x.length;i++)if(!Object.hasOwn(Object.getOwnPropertyDescriptor(x,String(i))??{},'value'))throw new TypeError('array accessor');
  return x;
}
const ROOT_FIELDS=['version','config','rng','tick','organisms','genomes','lineages','events','nextEventId','retention','nextId','nextGenomeId','nextLineageId','patches','stats','flows','flowCompensation','provenance'];
const TUNABLE=['influx','harvestAmount','instructionCost','memoryCost','allocationCost','copyCost','editCost','moveCost','childEnergy','recycleFraction','mutationRate','insertionRate','deletionRate','maxAge','slice'];
const EXPANDABLE=['patches','maxPopulation','maxMemory','archiveLimit','lineageLimit'];
function changedConfig(current,changes) {shape(changes,[],TUNABLE);return configuration({...current,...changes});}
const STAT_FIELDS=['births','deaths','mutations','copies','instructions','failedAllocations','reads','writes','moves'];
const FLOW_FIELDS=['initialResources','initialEnergy','injectedEnergy','influxAccepted','influxSpilled','harvested','spentInstruction','spentMemory','spentAllocation','spentCopy','spentEdit','spentMove','recycled','deathLoss','childTransferred'];
const RETENTION_FIELDS=['eventsDropped','genomesDropped','lineagesDropped','tracesDropped'];
const count=(x,max=1e15)=>number(x,0,max,true,'counter');
const identity=(x,max=1e15)=>number(x,1,max,true,'identity');
function text(x,max=100) {if(typeof x!=='string'||x.length>max)throw new TypeError('text bound');return x;}
const childCapacity=(length,c)=>Math.min(c.maxGenome,length+Math.max(1,Math.floor(length/4)));
function validateSnapshot(s) {
  shape(s,ROOT_FIELDS);if(s.version!==2)throw new RangeError('snapshot version 2（単一配列版）が必要です。旧版の状態は読み込めません');
  if(s.provenance!==null) {
    shape(s.provenance,['action','parentTick','label','organismId','habitat']);
    if(!['branch','isolate'].includes(s.provenance.action)||!['continued','fresh'].includes(s.provenance.habitat))throw new TypeError('provenance');
    count(s.provenance.parentTick,1e9);text(s.provenance.label,100);if(s.provenance.organismId!==null)identity(s.provenance.organismId);
  }
  shape(s.config,Object.keys(DEFAULTS));const c=configuration(s.config);
  count(s.tick,1e9);identity(s.rng,4294967295);
  for(const k of ['nextId','nextGenomeId','nextLineageId','nextEventId'])identity(s[k]);
  shape(s.stats,STAT_FIELDS);for(const k of STAT_FIELDS)count(s.stats[k]);
  shape(s.retention,RETENTION_FIELDS);for(const k of RETENTION_FIELDS)count(s.retention[k]);
  shape(s.flows,FLOW_FIELDS);for(const k of FLOW_FIELDS)number(s.flows[k],0,1e18,false,k);
  shape(s.flowCompensation,FLOW_FIELDS);for(const k of FLOW_FIELDS)number(s.flowCompensation[k],-1000,1000,false,k);
  array(s.patches,c.patches,c.patches);for(const p of s.patches){array(p,2,2);for(const v of p)number(v,0,c.resourceCap);}
  array(s.genomes,c.archiveLimit);const genomes=new Map(),sequences=new Set();
  for(const g of s.genomes) {
    shape(g,['id','code']);identity(g.id,s.nextGenomeId-1);array(g.code,c.maxGenome,c.minGenome);genomeCode(g.code,c);
    const key=g.code.join(',');if(genomes.has(g.id)||sequences.has(key))throw new TypeError('duplicate genome');genomes.set(g.id,g);sequences.add(key);
  }
  array(s.lineages,c.lineageLimit);const lineages=new Map();
  for(const l of s.lineages) {
    shape(l,['id','parentId','genomeId','founderId','birthTick','births','deaths']);identity(l.id,s.nextLineageId-1);
    if(l.parentId!==null)identity(l.parentId,l.id-1);
    identity(l.genomeId,s.nextGenomeId-1);identity(l.founderId,s.nextId-1);count(l.birthTick,s.tick);count(l.births,s.nextId-1);count(l.deaths,l.births);
    if(lineages.has(l.id))throw new TypeError('duplicate lineage');lineages.set(l.id,l);
  }
  array(s.organisms,c.maxPopulation);const ids=new Set();let memory=0;
  for(const o of s.organisms) {
    shape(o,['id','parentId','lineage','genomeId','code','energy','patch','ip','readHead','child','age','trace','traceDropped','register','head']);
    identity(o.id,s.nextId-1);if(ids.has(o.id))throw new TypeError('duplicate organism');ids.add(o.id);
    if(o.parentId!==null)identity(o.parentId,o.id-1);
    const g=genomes.get(o.genomeId),l=lineages.get(o.lineage);
    if(!g||!l||l.genomeId!==o.genomeId)throw new TypeError('dangling active identity');
    genomeCode(o.code,c);
    // The archive records birth identity; it is never a VM copy source.
    if(g.code.length!==o.code.length)throw new TypeError('birth genome length mismatch');
    number(o.energy,0,c.maxEnergy);count(o.patch,c.patches-1);count(o.ip,o.code.length-1);count(o.readHead,o.code.length);count(o.age,1000000);count(o.traceDropped,s.retention.tracesDropped);
    number(o.register,-32768,32767,true,'register');count(o.head,c.maxGenome-1);
    memory+=o.code.length;
    if(o.child!==null) {
      shape(o.child,['capacity','code']);identity(o.child.capacity,c.maxGenome);array(o.child.code,o.child.capacity);genomeCode(o.child.code,c,true);memory+=o.child.capacity;
      if(o.child.capacity!==childCapacity(o.code.length,c)||o.child.code.length>2*o.readHead)throw new TypeError('invalid copy progress or reservation');
    }
    array(o.trace,c.traceLimit);
    for(const t of o.trace) {
      shape(t,['tick','ip','opcode','op','energy','patch']);count(t.tick,s.tick);count(t.ip,o.code.length-1);count(t.opcode,OPS.length-1);
      if(t.op!==OPS[t.opcode])throw new TypeError('trace opcode mismatch');number(t.energy,0,c.maxEnergy);count(t.patch,c.patches-1);
    }
  }
  if(memory>c.maxMemory)throw new RangeError('memory capacity');
  array(s.events,c.historyLimit);let last=0;
  for(const e of s.events) {
    shape(e,['seq','tick','type'],['id','lineage','parentId','genomeId','capacity','position','count','partnerId','before','after','action','changes','label','reason']);
    identity(e.seq,s.nextEventId-1);if(e.seq<=last)throw new TypeError('event order');last=e.seq;count(e.tick,s.tick);text(e.type,40);
    for(const k of ['id','lineage','genomeId'])if(e[k]!==undefined)identity(e[k],s[k==='id'?'nextId':k==='lineage'?'nextLineageId':'nextGenomeId']-1);
    if(e.parentId!==undefined&&e.parentId!==null)identity(e.parentId,s.nextId-1);
    if(e.capacity!==undefined)identity(e.capacity,c.maxGenome);
    if(e.position!==undefined)count(e.position,c.maxGenome-1);
    if(e.count!==undefined)count(e.count,3);
    if(e.partnerId!==undefined)identity(e.partnerId,s.nextId-1);
    for(const k of ['before','after'])if(e[k]!==undefined)count(e[k],OPS.length-1);
    if(e.action!==undefined)text(e.action,20);
    if(e.label!==undefined)text(e.label,100);
    if(e.reason!==undefined)text(e.reason,40);
    if(e.changes!==undefined){if(e.action==='expand'){shape(e.changes,[],EXPANDABLE);for(const [key,value] of Object.entries(e.changes)){const [lo,hi,int]=RANGES[key];number(value,lo,hi,!!int,key);}}else changedConfig(c,e.changes);}
  }
  if(s.nextEventId!==s.retention.eventsDropped+s.events.length+1)throw new TypeError('event retention mismatch');
  const f=s.flows,input=f.initialResources+f.initialEnergy+f.injectedEnergy+f.influxAccepted;
  const dissipated=f.spentInstruction+f.spentMemory+f.spentAllocation+f.spentCopy+f.spentEdit+f.spentMove+f.deathLoss;
  const remaining=s.patches.reduce((n,p)=>n+p[0]+p[1],0)+s.organisms.reduce((n,o)=>n+o.energy,0);
  if(Math.abs(input-remaining-dissipated)>1e-7*Math.max(1,input))throw new TypeError('energy ledger mismatch');
  return c;
}
export class World {
  constructor(input={}) {
    shape(input,[],['seed',...Object.keys(DEFAULTS)]);const {seed=1,...config}=input;
    number(seed,0,4294967295,true,'seed');
    this.config=configuration(config); this.rng=seed>>>0 || 1; this.tick=0;
    this.organisms=[]; this.genomes=[]; this.lineages=[]; this.events=[];
    this.provenance=null;
    this.nextEventId=1;this.retention={eventsDropped:0,genomesDropped:0,lineagesDropped:0,tracesDropped:0};
    this.nextId=1; this.nextGenomeId=1; this.nextLineageId=1;
    this.patches=Array.from({length:this.config.patches},()=>[this.config.resourceCap,this.config.resourceCap]);
    this.stats=Object.fromEntries(STAT_FIELDS.map(k=>[k,0]));
    this.flows={...Object.fromEntries(FLOW_FIELDS.map(k=>[k,0])),initialResources:this.config.patches*this.config.resourceCap*2,initialEnergy:this.config.inoculate?this.config.initialEnergy:0};
    this.flowCompensation=Object.fromEntries(FLOW_FIELDS.map(k=>[k,0]));
    if(this.config.inoculate) this.add(ANCESTOR,0,this.config.initialEnergy,null);
  }
  snapshot() {return clone({version:2,...this});}
  static from(snapshot) {
    validateSnapshot(snapshot);
    const w=Object.create(World.prototype),data=clone(snapshot);delete data.version;Object.assign(w,data);return w;
  }
  random() { let x=this.rng; x^=x<<13;x^=x>>>17;x^=x<<5;this.rng=x>>>0;return this.rng/4294967296; }
  guard(rounds) {
    const room=rounds*this.config.maxPopulation*(this.config.slice*4+this.config.traceLimit+8)+8;
    for(const value of [this.nextId,this.nextGenomeId,this.nextLineageId,this.nextEventId,...Object.values(this.stats),...Object.values(this.retention)])if(value>1e15-room)throw new RangeError('finite counter horizon reached');
    for(const value of Object.values(this.flows))if(value>1e18-room*1000000)throw new RangeError('finite flow horizon reached');
  }
  index() {
    if(!INDEX.has(this))INDEX.set(this,{genomes:new Map(this.genomes.map(g=>[g.code.join(','),g])),lineages:new Map(this.lineages.map(l=>[l.id,l])),memory:this.organisms.reduce((n,o)=>n+o.code.length+(o.child?.capacity||0),0)});
    return INDEX.get(this);
  }
  memory() { return this.index().memory; }
  credit(category,amount) {
    const corrected=amount-this.flowCompensation[category],sum=this.flows[category]+corrected;
    this.flowCompensation[category]=(sum-this.flows[category])-corrected;this.flows[category]=sum;
  }
  spend(o,amount,category) {
    const actual=Math.min(o.energy,amount);o.energy-=actual;this.credit(category,actual);return actual;
  }
  event(type,data={}) {
    this.events.push({seq:this.nextEventId++,tick:this.tick,type,...data});
    if(this.events.length>this.config.historyLimit){this.events.shift();this.retention.eventsDropped++;}
  }
  trim() {
    for(const [key,field,limit] of [['genomes','genomeId','archiveLimit'],['lineages','lineage','lineageLimit']]) {
      if(this[key].length<=this.config[limit])continue;
      const pinned=new Set(this.organisms.map(o=>o[field]));
      while(this[key].length>this.config[limit]) {
        const index=this[key].findIndex(x=>!pinned.has(x.id));
        if(index<0)throw new Error('archive capacity invariant');
        const [removed]=this[key].splice(index,1);
        this.index()[key].delete(key==='genomes'?removed.code.join(','):removed.id);this.retention[`${key}Dropped`]++;
      }
    }
  }
  genome(code) {
    const index=this.index(),key=code.join(',');let g=index.genomes.get(key);
    if(!g) {g={id:this.nextGenomeId++,code:[...code]};this.genomes.push(g);index.genomes.set(key,g);} return g.id;
  }
  add(code,patch,energy,parent) {
    const genomeId=this.genome(code), id=this.nextId++;
    let lineage=parent&&parent.genomeId===genomeId ? parent.lineage : this.nextLineageId++;
    const index=this.index();
    if(!index.lineages.has(lineage)){const l={id:lineage,parentId:parent?.lineage??null,genomeId,founderId:id,birthTick:this.tick,births:0,deaths:0};this.lineages.push(l);index.lineages.set(lineage,l);}
    index.lineages.get(lineage).births++;
    const o={id,parentId:parent?.id??null,lineage,genomeId,code:[...code],energy,patch,ip:0,readHead:0,child:null,age:0,trace:[],traceDropped:0,register:0,head:0};
    this.organisms.push(o);index.memory+=code.length;this.trim();
    this.event(parent?'birth':'inoculation',{id,lineage,parentId:o.parentId,genomeId});return o;
  }
  execute(o) {
    if(o.energy<this.config.instructionCost){this.spend(o,o.energy,'spentInstruction');return;}
    const ip=o.ip,op=o.code[ip];o.ip=(o.ip+1)%o.code.length;
    this.spend(o,this.config.instructionCost,'spentInstruction');this.stats.instructions++;
    notifyObserver(this,'instruction',this.tick,o.patch,op);
    o.trace.push({tick:this.tick,ip,opcode:op,op:OPS[op],energy:o.energy,patch:o.patch});
    if(o.trace.length>this.config.traceLimit){o.trace.shift();o.traceDropped++;this.retention.tracesDropped++;}
    switch(OPS[op]) {
      case 'HARVEST0':case 'HARVEST1': {
        const ch=op===1?0:1, amount=Math.max(0,Math.min(this.config.harvestAmount,this.patches[o.patch][ch],this.config.maxEnergy-o.energy));
        this.patches[o.patch][ch]-=amount;o.energy+=amount;this.credit('harvested',amount);break;
      }
      case 'ALLOC': {
        const capacity=childCapacity(o.code.length,this.config);
        const reason=o.child?'existing-buffer':this.organisms.length>=this.config.maxPopulation?'population':this.memory()+capacity>this.config.maxMemory?'memory':o.energy<capacity*this.config.allocationCost?'energy':null;
        if(reason) {this.stats.failedAllocations++;this.event('allocation-failed',{id:o.id,lineage:o.lineage,reason});break;}
        this.spend(o,capacity*this.config.allocationCost,'spentAllocation');this.index().memory+=capacity;o.child={capacity,code:[]};o.readHead=0;this.event('allocation',{id:o.id,lineage:o.lineage,capacity});break;
      }
      case 'COPY':case 'COPY_R':
        if(o.child&&o.readHead<o.code.length&&o.energy>=this.config.copyCost) {
          const before=this.stats.mutations;let value=OPS[op]==='COPY_R'?((o.register%OPS.length)+OPS.length)%OPS.length:o.code[o.readHead];o.readHead++;
          if(this.config.mutationRate>0&&this.random()<this.config.mutationRate) {
            value=(value+1+Math.floor(this.random()*(OPS.length-1)))%OPS.length;this.stats.mutations++;
          }
          if(this.config.deletionRate>0&&this.random()<this.config.deletionRate) this.stats.mutations++;
          else if(o.child.code.length<o.child.capacity) o.child.code.push(value);
          if(this.config.insertionRate>0&&this.random()<this.config.insertionRate&&o.child.code.length<o.child.capacity) {
            o.child.code.push(Math.floor(this.random()*OPS.length));this.stats.mutations++;
          }
          this.spend(o,this.config.copyCost,'spentCopy');this.stats.copies++;
          if(this.stats.mutations>before)this.event('mutation',{id:o.id,lineage:o.lineage,position:o.readHead-1,count:this.stats.mutations-before});
        }break;
      case 'IF_MORE':if(!o.child||o.readHead>=o.code.length)o.ip=(o.ip+1)%o.code.length;break;
      case 'JUMP_COPY': {
        for(let k=1;k<=o.code.length;k++) {const p=(o.ip-1-k+o.code.length*2)%o.code.length;if(['COPY','COPY_R'].includes(OPS[o.code[p]])){o.ip=p;break;}}break;
      }
      case 'DIVIDE': {
        if(!o.child||o.readHead!==o.code.length||o.child.code.length<this.config.minGenome||o.energy<this.config.childEnergy*2||this.organisms.length>=this.config.maxPopulation||this.memory()-o.child.capacity+o.child.code.length>this.config.maxMemory) break;
        const code=o.child.code, energy=o.energy/2;o.energy-=energy;this.index().memory-=o.child.capacity;o.child=null;
        this.add(code,o.patch,energy,o);this.credit('childTransferred',energy);this.stats.births++;break;
      }
      case 'JUMP_START':o.ip=0;break;
      case 'INC':o.register=((o.register+1+32768)&65535)-32768;break;
      case 'DEC':o.register=((o.register-1+32768)&65535)-32768;break;
      case 'IF_ZERO':if(o.register!==0)o.ip=(o.ip+1)%o.code.length;break;
      case 'SEEK':o.head=(o.head+1)%this.config.maxGenome;break;
      case 'MOVE':
        if(o.energy>=this.config.moveCost){this.spend(o,this.config.moveCost,'spentMove');o.patch=(o.patch+(o.register&1?-1:1)+this.config.patches)%this.config.patches;this.stats.moves++;}break;
      case 'READ': {
        const neighbor=this.organisms.find(n=>n.id!==o.id&&n.patch===o.patch);
        if(neighbor){o.register=neighbor.code[o.head%neighbor.code.length];this.stats.reads++;this.event('read',{id:o.id,lineage:o.lineage,partnerId:neighbor.id});}
        if(OBSERVERS.get(this)?.observer)notifyObserver(this,'read',{tick:this.tick,patch:o.patch,sourceId:o.id,sourceLineage:o.lineage,sourceGenomeId:o.genomeId,sourceCode:[...o.code],targetId:neighbor?.id??null,targetLineage:neighbor?.lineage??null,targetGenomeId:neighbor?.genomeId??null,targetCode:neighbor?[...neighbor.code]:null,value:neighbor?o.register:null,head:o.head,success:!!neighbor});
        break;
      }
      case 'WRITE':
        if(o.energy>=this.config.editCost) {
          this.spend(o,this.config.editCost,'spentEdit');const position=o.head%o.code.length,before=o.code[position],after=((o.register%OPS.length)+OPS.length)%OPS.length;
          o.code[position]=after;this.stats.writes++;this.event('write',{id:o.id,lineage:o.lineage,position,before,after});
        }break;
    }
  }
  step(n=1) {
    if(!Number.isInteger(n)||n<0||n>100000)throw new RangeError('step must be an integer 0..100000');
    if(this.tick+n>1e9)throw new RangeError('finite tick horizon reached');
    if(n>0)this.guard(n);
    for(let t=0;t<n;t++) {
      this.tick++;
      for(const p of this.patches)for(let c=0;c<2;c++) {
        const added=Math.min(this.config.influx,this.config.resourceCap-p[c]);p[c]+=added;
        this.credit('influxAccepted',added);this.credit('influxSpilled',this.config.influx-added);
      }
      for(const o of [...this.organisms]) {
        o.age++;this.spend(o,this.config.memoryCost*(o.code.length+(o.child?.capacity||0)),'spentMemory');
        for(let i=0;i<this.config.slice&&o.energy>0;i++)this.execute(o);
        if(o.energy<=0||o.age>=this.config.maxAge)this.remove(o);
      }
      notifyObserver(this,'sample',this);
    }
    return this.observe();
  }
  remove(o) {
    this.event('death',{id:o.id,lineage:o.lineage,parentId:o.parentId,genomeId:o.genomeId});
    this.retention.tracesDropped+=o.trace.length;
    this.index().lineages.get(o.lineage).deaths++;
    this.index().memory-=o.code.length+(o.child?.capacity||0);
    const recycled=Math.min(o.energy*this.config.recycleFraction,this.config.resourceCap-this.patches[o.patch][0]);
    this.patches[o.patch][0]+=recycled;this.credit('recycled',recycled);this.credit('deathLoss',o.energy-recycled);
    this.organisms=this.organisms.filter(x=>x.id!==o.id);this.stats.deaths++;
  }
  resources() {
    const total=this.patches.reduce((n,p)=>n+p[0]+p[1],0),energy=this.organisms.reduce((n,o)=>n+o.energy,0),f=this.flows;
    const input=f.initialResources+f.initialEnergy+f.injectedEnergy+f.influxAccepted;
    const dissipated=f.spentInstruction+f.spentMemory+f.spentAllocation+f.spentCopy+f.spentEdit+f.spentMove+f.deathLoss;
    return {patches:this.patches.map((channels,id)=>({id,channels:[...channels]})),total,energy,memory:this.memory(),flows:clone(f),dissipated,balanceError:input-total-energy-dissipated};
  }
  observe(kind='summary',params={}) {
    const extra={summary:[],survey:[],resources:[],compare:['snapshot'],population:[],lineages:['aliveOnly'],trace:['id'],events:['since','until','lineage','id','type'],genome:['id'],diff:['a','b']}[kind];
    if(!extra)throw new RangeError('unknown observation');shape(params,[],['offset','limit',...extra]);
    if(params.aliveOnly!==undefined&&typeof params.aliveOnly!=='boolean')throw new TypeError('aliveOnly must be boolean');
    for(const k of ['id','a','b','lineage'])if(params[k]!==undefined)identity(params[k]);
    const offset=number(params.offset??0,0,1000000000,true,'offset');
    const limit=number(params.limit??(kind==='trace'?100:1000),0,1000,true,'limit');
    const page=items=>clone({items:items.slice(offset,offset+limit),total:items.length,offset,limit,hasMore:offset+limit<items.length,retention:this.retention});
    const lineageCounts=()=>{const counts=new Map();for(const o of this.organisms)counts.set(o.lineage,(counts.get(o.lineage)||0)+1);return counts;};
    const lineageRows=entries=>{const gids=new Set(this.genomes.map(g=>g.id)),lids=this.index().lineages;return entries.map(([l,population])=>({...l,population,parentRetained:l.parentId===null||lids.has(l.parentId),genomeRetained:gids.has(l.genomeId)}));};
    switch(kind) {
      case 'summary':return clone({tick:this.tick,population:this.organisms.length,stats:this.stats,config:this.config,resources:this.resources(),retention:this.retention});
      case 'survey': {
        const s=this.observe(),counts=new Map(),births=new Set();delete s.resources.patches;
        for(const o of this.organisms){const key=o.code.join(',');counts.set(key,(counts.get(key)||0)+1);births.add(o.genomeId);}
        const lineages=lineageCounts();
        return {...s,liveBirthGenotypes:births.size,liveCurrentSequences:counts.size,liveLineageCount:lineages.size,topCurrentSequences:[...counts].sort((a,b)=>b[1]-a[1]).slice(0,5),topLineages:lineageRows([...lineages].sort((a,b)=>b[1]-a[1]||a[0]-b[0]).slice(0,5).map(([id,n])=>[this.index().lineages.get(id),n]))};
      }
      case 'resources':return this.resources();
      case 'compare': {
        const other=World.from(params.snapshot),a=this.observe(),b=other.observe();
        return {equal:equalTree(this.snapshot(),other.snapshot()),tickDelta:a.tick-b.tick,populationDelta:a.population-b.population,energyDelta:a.resources.energy-b.resources.energy,resourceDelta:a.resources.total-b.resources.total,stats:Object.fromEntries(Object.keys(a.stats).map(k=>[k,a.stats[k]-b.stats[k]]))};
      }
      case 'population':return page(this.organisms);
      case 'lineages':{const counts=lineageCounts();return page(lineageRows(this.lineages.filter(l=>!params.aliveOnly||counts.has(l.id)).map(l=>[l,counts.get(l.id)||0])));}
      case 'trace': {
        const o=this.organisms.find(o=>o.id===params.id);return {...page(o?.trace??[]),id:params.id??null,dropped:o?.traceDropped??null,missing:!o};
      }
      case 'events': {
        const since=number(params.since??0,0,1000000000,true,'since'),until=number(params.until??1000000000,0,1000000000,true,'until');
        if(params.id!==undefined)number(params.id,1,Number.MAX_SAFE_INTEGER,true,'id');
        if(params.lineage!==undefined)number(params.lineage,1,Number.MAX_SAFE_INTEGER,true,'lineage');
        if(params.type!==undefined&&(typeof params.type!=='string'||params.type.length>40))throw new TypeError('event type');
        return {...page(this.events.filter(e=>e.tick>=since&&e.tick<=until&&(params.type===undefined||e.type===params.type)&&(params.id===undefined||e.id===params.id)&&(params.lineage===undefined||e.lineage===params.lineage))),firstRetainedSeq:this.events[0]?.seq??this.nextEventId};
      }
      case 'diff': {
        const a=this.genomes.find(g=>g.id===params.a),b=this.genomes.find(g=>g.id===params.b);if(!a||!b)return {a:params.a??null,b:params.b??null,missing:true,changes:[]};
        const changes=[];for(let i=0;i<Math.max(a.code.length,b.code.length);i++)if(a.code[i]!==b.code[i])changes.push({index:i,a:a.code[i]??null,b:b.code[i]??null});return {a:a.id,b:b.id,changes};
      }
      case 'genome': {const g=this.genomes.find(g=>g.id===params.id);return g?{id:g.id,code:[...g.code],disassembly:g.code.map((v,i)=>`${i}: ${OPS[v]}`)}:null;}
      default:throw new RangeError('unknown observation');
    }
  }
  intervene(action,params={}) {
    this.guard(1);
    object(params,'intervention');
    if(action==='expand') {
      shape(params,[],EXPANDABLE);const config=configuration({...this.config,...params});
      if(EXPANDABLE.some(key=>config[key]<this.config[key]))throw new RangeError('expansion cannot shrink the world');
      // New sites start empty; ordinary influx fills them without inventing energy.
      const added=Array.from({length:config.patches-this.config.patches},()=>[0,0]);
      this.config=config;this.patches.push(...added);
      this.event('intervention',{action,changes:clone(params)});return clone(config);
    }
    if(action==='config') {
      const config=changedConfig(this.config,params);this.config=config;
      this.event('intervention',{action,changes:clone(params)});return clone(config);
    }
    if(action==='branch') {
      shape(params,[],['label','config']);const label=text(params.label??'',100);
      const config=changedConfig(this.config,params.config??{}),child=World.from(this.snapshot());child.config=config;
      child.provenance={action,parentTick:this.tick,label,organismId:null,habitat:'continued'};
      child.event('intervention',{action,label,changes:clone(params.config??{})});return child.snapshot();
    }
    if(action==='isolate') {
      shape(params,['id']);identity(params.id);const selected=this.organisms.find(o=>o.id===params.id);if(!selected)throw new RangeError('organism not found');
      const child=new World({...this.config,inoculate:false,seed:this.rng});
      child.tick=this.tick;child.nextId=this.nextId;child.nextGenomeId=this.nextGenomeId;child.nextLineageId=this.nextLineageId;
      child.organisms=[clone(selected)];child.genomes=[clone(this.genomes.find(g=>g.id===selected.genomeId))];child.lineages=[clone(this.lineages.find(l=>l.id===selected.lineage))];
      child.retention={eventsDropped:this.nextEventId-1,genomesDropped:this.retention.genomesDropped+this.genomes.length-1,lineagesDropped:this.retention.lineagesDropped+this.lineages.length-1,tracesDropped:this.retention.tracesDropped+this.organisms.filter(o=>o.id!==selected.id).reduce((n,o)=>n+o.trace.length,0)};
      child.nextEventId=this.nextEventId;child.flows.initialEnergy=selected.energy;
      child.provenance={action,parentTick:this.tick,label:'',organismId:selected.id,habitat:'fresh'};
      child.event('intervention',{action,id:selected.id});return child.snapshot();
    }
    if(action==='remove') {
      shape(params,['id']);identity(params.id);const o=this.organisms.find(o=>o.id===params.id);if(!o)throw new RangeError('organism not found');
      this.event('intervention',{action,id:o.id,lineage:o.lineage});this.remove(o);return {removed:o.id};
    }
    if(action==='inject') {
      shape(params,['genome'],['patch','energy']);const code=genomeCode(params.genome,this.config);
      const patch=number(params.patch??0,0,this.config.patches-1,true,'patch');
      const energy=number(params.energy??this.config.initialEnergy,0,this.config.maxEnergy,false,'energy');
      if(this.organisms.length>=this.config.maxPopulation||this.memory()+code.length>this.config.maxMemory)throw new RangeError('injection capacity exhausted');
      const o=this.add(code,patch,energy,null);this.credit('injectedEnergy',energy);this.event('intervention',{action,id:o.id,lineage:o.lineage});return {id:o.id};
    }
    throw new RangeError('unknown intervention');
  }
}
