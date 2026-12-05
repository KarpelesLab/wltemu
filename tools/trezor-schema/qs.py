import struct,re
BASE=0x08060000
def load_qstrs(b):
    """Walk the MicroPython static qstr pool chain. Returns list name[qstr]."""
    # find a pool whose prev==0 (core pool); then chase forward
    pools={}
    # candidates: headers that point to each other; locate last pool by scanning for chain
    # brute: find all offsets where a plausible pool header exists
    def hdr(off):
        prev,tpl,alloc,ln,h,l=struct.unpack_from('<IIIIII',b,off)
        return prev,tpl&0x7fffffff,ln,h,l
    # start from core pool: prev==0, total_prev_len==0, and first qstr strings '' ''
    # find by searching for pools linked by prev pointers (scan 4-aligned)
    found={}
    for off in range(0,len(b)-24,4):
        prev,tpl,ln,h,l=hdr(off)
        if 0<ln<20000 and tpl<70000 and (prev==0 or BASE<=prev<BASE+len(b)) and BASE<=h<BASE+len(b) and BASE<=l<BASE+len(b):
            if tpl==0 and prev!=0: continue
            found[off]=(prev,tpl,ln,h,l)
    # build chain: choose pools whose prev chain ends at prev==0 tpl==0 and tpl consistent
    best=None
    for off,(prev,tpl,ln,h,l) in found.items():
        chain=[off]; ok=True; cur=off
        while found[cur][0]!=0:
            nxt=found[cur][0]-BASE
            if nxt not in found: ok=False;break
            if found[nxt][1]+found[nxt][2]!=found[cur][1]: ok=False;break
            chain.append(nxt); cur=nxt
        if ok and found[cur][1]==0 and (best is None or len(chain)>len(best)):
            best=chain
    names=[]
    for off in reversed(best):
        prev,tpl,ln,h,l=found[off]
        assert tpl==len(names)
        ptrs=struct.unpack_from('<%dI'%ln,b,off+24)
        lens=b[l-BASE:l-BASE+ln]
        for i,p in enumerate(ptrs):
            a=p-BASE
            names.append(b[a:a+lens[i]].decode('latin1'))
    return names,[hex(o) for o in reversed(best)]
