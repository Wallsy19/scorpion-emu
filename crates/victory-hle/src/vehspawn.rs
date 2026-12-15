//! The menu's vehicle spawner, through the title's own async script native.
//!
//! Addresses and VM encoding are for the observed title build. Every external
//! pointer is checked with ReadProcessMemory/VirtualQuery before use.

use std::{sync::{Mutex, atomic::{AtomicUsize, Ordering}}, time::{Duration, Instant}};

use crate::scriptvm::Encoding;

const PROGRAM_ID: u32 = 0x4839_1B87;
const CODE_PTR: usize = 0xE8;
const CODE_SIZE: usize = 0xF8;
const GET_PLAYER: usize = 0x0450_4480;
const GET_COORDS: usize = 0x03C0_9D00;
const PIN: usize = 0x0381_A110;
const UNPIN: usize = 0x0205_D410;
static BASE: AtomicUsize = AtomicUsize::new(0);
static WRAPPER: Mutex<Option<(usize, i32, Vec<u8>)>> = Mutex::new(None);
static FLIGHT: Mutex<Option<Flight>> = Mutex::new(None);
static LAST_POLL: Mutex<Option<Instant>> = Mutex::new(None);

struct Flight { holder: [u64; 4], task: usize, since: Instant }
static PENDING: Mutex<Option<(u64, Instant)>> = Mutex::new(None);

/// Counts the heap values seen at idle entries while an ask waits, logged once a second
/// (at most 20 times), so the rule for a usable heap can be settled from a run.
#[allow(dead_code)]
fn note_heap(heap:u32){
    static SEEN: Mutex<(Vec<(u32,u64)>,Option<Instant>,u32)> = Mutex::new((Vec::new(),None,0));
    let mut g=SEEN.lock().unwrap_or_else(|e|e.into_inner());
    if g.2>=20{return}
    match g.0.iter_mut().find(|e|e.0==heap){Some(e)=>e.1+=1,None=>if g.0.len()<16{g.0.push((heap,1))}}
    if g.1.is_none_or(|t|t.elapsed()>=Duration::from_secs(1)){
        g.1=Some(Instant::now());g.2+=1;
        let list=g.0.iter().map(|(h,n)|format!("{h}x{n}")).collect::<Vec<_>>().join(" ");
        tracing::info!(heaps=%list,"vehicle spawn: owner heap values at idle entries while waiting");
    }
}

fn stage() -> u8 {
    static S: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("VICTORY_SCRIPT_VEHICLE_STAGE").ok().and_then(|v| v.parse().ok()).filter(|s| (1..=4).contains(s)).unwrap_or(4))
}

static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn enabled() -> bool { ON.load(Ordering::Relaxed) }

pub fn initialize(base: usize) {
    ON.store(true, Ordering::Relaxed);
    BASE.store(base, Ordering::Relaxed);
    // What an earlier session asked for and never got must not drop in front of the player now.
    if let Some(home) = std::env::var_os("VICTORY_HOME") {
        let _ = std::fs::remove_file(std::path::PathBuf::from(home).join("vehicle-ask.txt"));
    }
    tracing::info!(stage = stage(), "vehicle spawn: enabled; waiting for learned wrapper program");
}

fn parse_ask(s: &str) -> Option<u64> {
    let s=s.trim();
    let h=s.strip_prefix("0x")?;
    (h.len()==16 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u64::from_str_radix(h,16).ok()).flatten()
}

const ASK_EVERY: Duration = Duration::from_millis(500);
static ASK_LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether [`idle`] has anything to do now: an ask waiting, a vehicle being made, or the time to
/// look for a new ask. Keeps the hook cheap on the script calls between.
pub(crate) fn due() -> bool {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        || FLIGHT.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        || ASK_LAST.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() >= ASK_EVERY)
}

fn take_ask() -> Option<u64> {
    let mut last=ASK_LAST.lock().unwrap_or_else(|e|e.into_inner());
    if last.is_some_and(|t|t.elapsed()<ASK_EVERY){return None} *last=Some(Instant::now()); drop(last);
    let path=std::env::var_os("VICTORY_HOME").map(std::path::PathBuf::from)?.join("vehicle-ask.txt");
    let text=match std::fs::read_to_string(&path){Ok(s)=>s,Err(_)=>return None};
    let _=std::fs::remove_file(path);
    let mut lines=text.lines(); let key=lines.next().and_then(parse_ask);
    if key.is_none() || lines.next().is_some(){tracing::warn!("vehicle spawn: rejected ask file; expected exactly one 0x plus 16 hex digit line");}
    key
}

fn read(at: usize,n:usize)->Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    let mut b=vec![0;n];let mut got=0;
    // SAFETY: reads this process only; failure is returned instead of faulting.
    (unsafe{ReadProcessMemory(-1isize as _,at as _,b.as_mut_ptr().cast(),n,&mut got)}!=0&&got==n).then_some(b)
}
fn u64at(a:usize)->Option<u64>{Some(u64::from_le_bytes(read(a,8)?.try_into().ok()?))}

fn committed_rw(at:usize,n:usize)->bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT,MEMORY_BASIC_INFORMATION,VirtualQuery,PAGE_READWRITE};
    // SAFETY: VirtualQuery fills the information record for an arbitrary address.
    let mut m:MEMORY_BASIC_INFORMATION=unsafe{std::mem::zeroed()};
    if unsafe{VirtualQuery(at as _,&mut m,std::mem::size_of::<MEMORY_BASIC_INFORMATION>())}==0{return false}
    m.State==MEM_COMMIT && m.Protect & 0xff==PAGE_READWRITE && at>=m.BaseAddress as usize && at.checked_add(n).is_some_and(|e|e<=(m.BaseAddress as usize).saturating_add(m.RegionSize))
}

/// End of the committed read-write region holding `at`.
fn region_end(at:usize)->Option<usize>{
    use windows_sys::Win32::System::Memory::{MEM_COMMIT,MEMORY_BASIC_INFORMATION,VirtualQuery,PAGE_READWRITE};
    let mut m:MEMORY_BASIC_INFORMATION=unsafe{std::mem::zeroed()};
    // SAFETY: VirtualQuery fills the information record for an arbitrary address.
    if unsafe{VirtualQuery(at as _,&mut m,std::mem::size_of::<MEMORY_BASIC_INFORMATION>())}==0{return None}
    (m.State==MEM_COMMIT && m.Protect & 0xff==PAGE_READWRITE).then(|| (m.BaseAddress as usize).saturating_add(m.RegionSize))
}

/// Stage 4, the default: the route scripthook-vi's notes (docs/TRAINER.md §5, confirmed in
/// their game runs 2026-11-27) describe for vehicles, written here from that description. The
/// game's own ped-creation wrapper in program 48391b87 (code +0x18247) already passes a valid
/// task type token of that program, so it is read from game memory at run time, each of its nine
/// instructions is decoded and checked, and only two operands change: the task type
/// (0x517 -> 0xAFA, the vehicle task in that program's type space) and the native
/// (VI_CREATE_PED_ASYNC 0x4BC8CF0 -> VI_CREATE_VEHICLE_ASYNC 0x4A80260). Stage 3 took its task
/// token 0xB0FD from program 0e8e47d1, where the game's vehicle caller lives; in 48391b87 that
/// token names another type, which fits the 20:30 crash.
const PED_WRAPPER: usize = 0x18247;
fn from_ped_wrapper(enc:&Encoding, code:usize)->Option<Vec<u8>>{
    // (opcode, decoded operand) of each instruction; operands checked, then two replaced.
    let expected:[(u16,&[u8]);9]=[
        (0x83,&[0xD0]),                          // enter args=13
        (0x02,&[]),                              // ldarg.0
        (0x170,&[0x01,0x02]),                    // initobj.stk slots=1 args=2
        (0x74,&[0x00]),                          // stptr.u64 +0x0
        (0x1EA,&[0x01]),                         // ldarg.v4 1
        (0x07,&[0x03,0x0A]),                     // ldarg.n 3 count=10
        (0x2F,&[0x17,0x05,0x00,0x00]),           // const.f32 0x517 (task type)
        (0x8B,&[0xF0,0x8C,0xBC,0x04,0x0E,0x01]), // native 0x4bc8cf0 args=14 results=1
        (0x91,&[]),                              // ret.1
    ];
    let len:usize=expected.iter().map(|(_,o)|2+o.len()).sum();
    let bytes=read(code+PED_WRAPPER,len)?;
    let mut out=Vec::with_capacity(len); let mut at=0;
    for (i,(op,operand)) in expected.iter().enumerate(){
        let stored=u16::from_le_bytes([bytes[at],bytes[at+1]]);
        let got=enc.operand(&bytes[at+2..at+2+operand.len()]);
        if enc.opcode(stored)!=*op || got.as_slice()!=*operand{
            tracing::warn!(instruction=i,opcode=format_args!("{:#x}",enc.opcode(stored)),"vehicle spawn: the game's ped wrapper is not as expected; refusing");
            return None;
        }
        let new_operand:Vec<u8>=match i{
            6=>0x0000_0AFAu32.to_le_bytes().to_vec(),
            7=>[0x60,0x02,0xA8,0x04,0x0E,0x01].to_vec(),
            _=>operand.to_vec(),
        };
        out.extend_from_slice(&stored.to_le_bytes());
        out.extend_from_slice(&enc.store_operand(&new_operand));
        at+=2+operand.len();
    }
    tracing::info!("vehicle spawn: built from the game's ped wrapper (task 0xAFA, vehicle native)");
    Some(out)
}

fn locate(program:usize, base:usize)->Option<(usize,i32,Vec<u8>)>{
    if read(program+0x10,4)? != PROGRAM_ID.to_le_bytes(){return None}
    let code=u64at(program+CODE_PTR)? as usize; let size=u32::from_le_bytes(read(program+CODE_SIZE,4)?.try_into().ok()?) as usize;
    if code<0x10000 || size==0 || size>64*1024*1024{return None}
    // The wrapper goes in the zero tail of the committed read-write view the code ends in,
    // past everything non-zero in it (the code and what follows it, e.g. an import table),
    // with 4 KiB to spare. The first version rounded up to a page and then asked for 4 KiB
    // more than the rounding can give, so it never placed anything.
    let end=region_end(code+size-1)?;
    if end-code>64*1024*1024{tracing::warn!("vehicle spawn: program view too large to scan");return None}
    let bytes=read(code,end-code)?; let last=bytes.iter().rposition(|&b|b!=0)?;
    let start=(code+last+1+4096+15) & !15;
    let enc=unsafe{Encoding::read(base)}?;
    let wrapper=if stage()==4{from_ped_wrapper(&enc,code)?}else{enc.vehicle_wrapper_stage(stage())};
    if start.checked_add(wrapper.len())?>end{tracing::warn!("vehicle spawn: no zero tail big enough");return None}
    if !committed_rw(start,wrapper.len()) || read(start,wrapper.len())?.iter().any(|&b|b!=0){return None}
    tracing::info!(code=format_args!("{code:#x}"),size,view_end=format_args!("{end:#x}"),last_nonzero=format_args!("{:#x}",code+last),at=format_args!("{start:#x}"),"vehicle spawn: wrapper placement");
    let offset=start.checked_sub(code)?; let offset=i32::try_from(offset).ok()?;
    // SAFETY: range was validated as committed read-write, zero, wholly in one region.
    unsafe{std::ptr::copy_nonoverlapping(wrapper.as_ptr(),start as *mut u8,wrapper.len())};
    if read(start,wrapper.len())?!=wrapper{return None}
    tracing::info!("vehicle spawn: wrapper placed and verified"); Some((start,offset,wrapper))
}

fn coords(base:usize)->Option<[f32;3]>{
    let mut args=[0u64;16];let mut result=[0u64;8];let mut ctx=[0u64;8];
    args[2]=1;
    ctx[0]=args.as_mut_ptr() as u64;ctx[1]=result.as_mut_ptr() as u64;ctx[2]=0;
    let f:unsafe extern "C" fn(*mut u64)=unsafe{std::mem::transmute(base+GET_PLAYER)}; unsafe{f(ctx.as_mut_ptr())};
    args[0]=result[0];args[1]=result[1];
    ctx[2]=3; result.fill(0);
    let f:unsafe extern "C" fn(*mut u64)=unsafe{std::mem::transmute(base+GET_COORDS)}; unsafe{f(ctx.as_mut_ptr())};
    Some([f32::from_bits(result[0] as u32),f32::from_bits((result[0]>>32) as u32),f32::from_bits(result[1] as u32)])
}

fn make_block(key:u64,p:[f32;3])->[u8;96]{
    let mut b=[0u8;96]; b[0..8].copy_from_slice(&key.to_le_bytes()); b[0x1c..0x20].copy_from_slice(&(-1i32).to_le_bytes());
    for (i,v) in [p[0]+5.0,p[1],p[2],0.0].into_iter().enumerate(){b[0x20+i*4..0x24+i*4].copy_from_slice(&v.to_bits().to_le_bytes());}
    b[0x3a]=1; b[0x3c..0x40].copy_from_slice(&(-1i32).to_le_bytes());b[0x45]=1;
    b[0x54..0x58].copy_from_slice(&(-1.0f32).to_bits().to_le_bytes());b
}

fn pin(base:usize,task:u64, holder:&mut [u64;4]){
    let f:unsafe extern "C" fn(*mut u64,u64)=unsafe{std::mem::transmute(base+PIN)}; unsafe{f(holder.as_mut_ptr(),task)};
}
fn unpin(base:usize,holder:&mut [u64;4]){let f:unsafe extern "C" fn(*mut u64)=unsafe{std::mem::transmute(base+UNPIN)};unsafe{f(holder.as_mut_ptr())};}

pub(crate) fn idle(base:usize,thread:usize,program:usize,nest:u32,call_rva:usize,guarded:bool){
    if nest!=0||guarded{return}
    let ask=take_ask();
    let busy=FLIGHT.lock().unwrap_or_else(|e|e.into_inner()).is_some();
    if busy && ask.is_some(){tracing::warn!("vehicle spawn: dropped new ask; another task is in flight");}
    let mut flight=FLIGHT.lock().unwrap_or_else(|e|e.into_inner());
    if let Some(f)=flight.as_mut(){
        {let mut last=LAST_POLL.lock().unwrap_or_else(|e|e.into_inner());if last.is_some_and(|t|t.elapsed()<Duration::from_millis(100)){return}*last=Some(Instant::now());}
        let Some(b)=read(f.task+0x10,2) else{tracing::warn!("vehicle spawn: task became unreadable; releasing pin");unpin(base,&mut f.holder);*flight=None;return};let count=u16::from_le_bytes([b[0],b[1]]);let status=read(f.task+0x12,1).map_or(0,|x|x[0]);
        tracing::info!(count,status,task=format_args!("{:#x}",f.task),"vehicle spawn: task status");
        if status==5||f.since.elapsed()>Duration::from_secs(30){
            if let Some(e)=read(f.task+0x28,16){tracing::info!(entity_ref=%e.iter().map(|x|format!("{x:02x}")).collect::<String>(),"vehicle spawn: task result (entity ref per notes)");}
            unpin(base,&mut f.holder);tracing::info!("vehicle spawn: task unpinned");*flight=None;
        }
        return
    }
    drop(flight);
    // An ask waits here until an idle entry on a usable heap comes along (the 20:26 run read
    // heap 6 on the first entry and dropped the ask). Which values the owner field takes is
    // logged below until it is understood.
    if let Some(k)=ask{*PENDING.lock().unwrap_or_else(|e|e.into_inner())=Some((k,Instant::now()));}
    let mut pending=PENDING.lock().unwrap_or_else(|e|e.into_inner());
    let Some((key,asked))=*pending else{return};
    if asked.elapsed()>Duration::from_secs(20){tracing::warn!(model=format_args!("{key:#018x}"),"vehicle spawn: dropped ask; no idle entry within 20 s");*pending=None;return}
    let _ = asked;
    *pending=None; drop(pending);
    let mut slot=WRAPPER.lock().unwrap_or_else(|e|e.into_inner());
    if slot.as_ref().is_none_or(|(p,_,_)|*p!=program){*slot=locate(program,base);}
    let Some((addr,offset,code))=slot.as_ref() else{tracing::warn!("vehicle spawn: failed closed; no verified wrapper placement");return};
    if read(*addr,code.len()).as_deref()!=Some(code.as_slice()){tracing::error!("vehicle spawn: wrapper bytes changed; refusing call");return}
    let Some(p)=coords(base) else{tracing::warn!("vehicle spawn: player coordinates unavailable");return};
    // Caller sets heading=0 and its flag bytes at +0x3a/+0x45; block builder mirrors that layout.
    let block=make_block(key,p);
    let args=[u64::from_le_bytes(block[0..8].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[8..16].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[16..24].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[24..32].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[32..40].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[40..48].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[48..56].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[56..64].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[64..72].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[72..80].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[80..88].try_into().unwrap_or([0;8])),u64::from_le_bytes(block[88..96].try_into().unwrap_or([0;8]))];
    let before=read(thread+0x10,1).map_or(0,|b|b[0]);let fnref=[*offset as u32 as u64,program as u64];let mut result=[0u64;2];
    // Stage 4 takes 13 cells: the 12 block cells as the vehicle native reads them, then its
    // cancellation-token cell, left 0 (none). Stages 1-3 take the 12 block cells.
    let mut args13=[0u64;13]; args13[..12].copy_from_slice(&args); let argc:u32=if stage()==4{13}else{12};
    tracing::info!(stage=stage(),model=format_args!("{key:#018x}"),pos=?p,thread=format_args!("{thread:#x}"),offset,"vehicle spawn: calling the wrapper");
    let f:unsafe extern "C" fn(usize,*const u8,u32,*const u64,*mut u64,u32)=unsafe{std::mem::transmute(base+call_rva)};
    crate::scriptvm::under_heap_2(base,"vehicle",||unsafe{f(thread,fnref.as_ptr().cast(),argc,args13.as_ptr(),result.as_mut_ptr(),1)});
    // SAFETY: restore exactly the thread state byte observed immediately before our call.
    unsafe{((thread+0x10) as *mut u8).write_volatile(before)};
    if stage()<3{tracing::info!(stage=stage(),result=format_args!("{:#x}",result[0]),"vehicle spawn: stage test returned; nothing pinned");return}
        if result[0]==0{tracing::warn!("vehicle spawn: creation returned a null task");return}
    let mut h=[0u64;4];crate::scriptvm::under_heap_2(base,"vehicle pin",||pin(base,result[0],&mut h));
    tracing::info!(model=format_args!("{key:#018x}"),task=format_args!("{:#x}",result[0]),"vehicle spawn: task pinned");
    *FLIGHT.lock().unwrap_or_else(|e|e.into_inner())=Some(Flight{holder:h,task:result[0] as usize,since:Instant::now()});
}

#[cfg(test)]mod tests{use super::*;#[test]fn ask_parser_requires_one_full_key(){assert_eq!(parse_ask("0x0123456789abcdef"),Some(0x0123456789abcdef));for s in ["123456789abcdef0","0x1234","0x0123456789abcdeg","0X0123456789abcdef",""]{assert_eq!(parse_ask(s),None)}}#[test]fn block_has_expected_fields(){let b=make_block(0x1122334455667788,[1.,2.,3.]);assert_eq!(&b[..8],&0x1122334455667788u64.to_le_bytes());assert_eq!(f32::from_bits(u32::from_le_bytes(b[0x20..0x24].try_into().unwrap())),6.);assert_eq!(f32::from_bits(u32::from_le_bytes(b[0x2c..0x30].try_into().unwrap())),0.);assert_eq!(b[0x3a],1);assert_eq!(b[0x45],1)}}
