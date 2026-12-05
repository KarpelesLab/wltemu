import struct
BASE=0x08060000
def find_frozen_modules(b, names):
    """Find mp_frozen_module_t {qstr_table*, obj_table*, rc*} whose qstr_table[0] is a '*.py' qstr."""
    out={}
    for off in range(0,len(b)-12,4):
        qt,ot,rc=struct.unpack_from('<III',b,off)
        if not (BASE<=qt<BASE+len(b) and BASE<=rc<BASE+len(b)): continue
        if ot and not (BASE<=ot<BASE+len(b)): continue
        if qt!=BASE+off+12 and False: pass
        q0,q1=struct.unpack_from('<HH',b,qt-BASE)
        if q0<len(names) and q1<len(names) and names[q0].endswith('.py') and names[q1]=='<module>':
            out[names[q0]]=(off,qt-BASE,(ot-BASE) if ot else None,rc-BASE)
    return out
def uvarint(b,i):
    v=0
    while True:
        c=b[i];i+=1;v=(v<<7)|(c&0x7f)
        if not c&0x80: return v,i
def svarint(b,i):
    v=-1 if b[i]&0x40 else 0
    while True:
        c=b[i];i+=1;v=(v<<7)|(c&0x7f)
        if not c&0x80: return v,i
def module_int_assignments(b,names,mod):
    """Decode a flat module body: returns {name: int} for NAME = <int> assignments."""
    off,qt,ot,rc=mod
    qtab=lambda i: names[struct.unpack_from('<H',b,qt+2*i)[0]]
    i=rc
    z=b[i];i+=1
    while z&0x80: z=b[i];i+=1
    # size info xIIIIIIC
    n_info=0;n=0
    while True:
        z=b[i];i+=1;n_info|=((z&0x7e)>>1)<<(6*n);n+=1
        if not z&0x80: break
    i+=n_info
    res={};stack=[]
    while True:
        op=b[i];i+=1
        if 0x70<=op<=0xaf: stack.append(op-0x80)
        elif op==0x22: v,i=svarint(b,i);stack.append(v)
        elif op==0x23:
            v,i=uvarint(b,i)
            p=struct.unpack_from('<I',b,ot+4*v)[0]
            stack.append(('obj',p))
        elif op==0x10: v,i=uvarint(b,i);stack.append(('str',qtab(v)))
        elif op==0x11: v,i=uvarint(b,i);stack.append(('name',qtab(v)))
        elif op==0x16:
            v,i=uvarint(b,i);val=stack.pop()
            if isinstance(val,int): res[qtab(v)]=val
        elif op==0x1b: v,i=uvarint(b,i);stack.pop();stack.pop();stack.append(('mod',qtab(v)))
        elif op==0x1c: v,i=uvarint(b,i);stack.append(('attr',qtab(v)))
        elif op==0x2a: v,i=uvarint(b,i);del stack[len(stack)-v:];stack.append(('tuple',))
        elif op==0x59: stack.pop()
        elif op==0x51: stack.append(None)
        elif op==0x63: return res
        else: raise ValueError('op %02x at %x'%(op,i-1))
