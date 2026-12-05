#!/usr/bin/env python3
"""Cross-check the extracted schema against a Trezor Model One image (nanopb 0.4
descriptors). Usage: python3 -I t1check.py T1.bin trezor-schema.json"""
import json,os,struct,sys
T1BASE=0x08010000
LT={0:'bool',1:'varint',2:'uvarint',3:'svarint',4:'fixed32',5:'fixed64',6:'bytes',7:'string',8:'submsg',9:'submsg_cb',0xa:'ext',0xb:'fixed_len_bytes'}
HT={0:'required',1:'optional',2:'repeated',3:'oneof'}
def load(b):
    # message map: 12-byte entries {u8 type, u8 dir('i'/'o'), u16 id, msgdesc*, handler*}
    import re
    best=None
    for m in re.finditer(rb'[a-z][io]\x00\x00',b):
        o=m.start()
        if o%4: continue
        p=o;ents=[]
        while True:
            t,d,i,f,fn=struct.unpack_from('<BBHII',b,p)
            if not (0x61<=t<=0x7a and d in (0x69,0x6f)): break
            ents.append((chr(t),chr(d),i,f)); p+=12
        if best is None or len(ents)>len(best[1]): best=(o,ents)
    return best
def desc(b,a):
    o=a-T1BASE
    fi,sub,dv,cb=struct.unpack_from('<IIII',b,o)
    fc,rc,lt=struct.unpack_from('<HHH',b,o+16)
    p=fi-T1BASE; fields=[]; si=0
    for _ in range(fc):
        w0=struct.unpack_from('<I',b,p)[0]; sc=w0&3; n=[1,2,4,8][sc]
        ws=struct.unpack_from('<%dI'%n,b,p); p+=4*n
        tag=(w0>>2)&0x3f; ty=(w0>>8)&0xff
        if sc==0: dsize=(w0>>28)&0xf
        elif sc==1: dsize=(ws[1]>>16)&0xfff; tag|=((ws[1]>>28)&0xf)<<6
        else: dsize=ws[3]  # 4/8-word: w1 size_offset, w2 data_offset, w3 data_size
        f={'tag':tag,'ltype':LT[ty&0xf],'htype':HT[(ty>>4)&3],'atype':ty>>6,'size':dsize}
        if ty&0xf in (8,9):
            f['sub']=struct.unpack_from('<I',b,sub-T1BASE+4*si)[0]; si+=1
        fields.append(f)
    return fields,lt
def compat(t2,t1):
    ty=t2['type'];lt=t1['ltype'];sz=t1['size']
    if ty=='bool': return lt=='bool'
    if ty=='uint32': return lt=='uvarint' and sz==4
    if ty=='uint64': return lt=='uvarint' and sz==8
    if ty in('sint32','sint64'): return lt=='svarint'
    if ty.startswith('enum:'): return lt in ('varint','uvarint')
    if ty=='string': return lt=='string'
    if ty=='bytes': return lt in('bytes','fixed_len_bytes')
    if ty.startswith('msg:'): return lt in('submsg','submsg_cb')
    return False
def main():
    b=open(os.path.expanduser(sys.argv[1]),'rb').read()
    S=json.load(open(sys.argv[2]))
    M=S['messages']; byid={}
    for n,m in M.items():
        if 'wire_id' in m and not m.get('wire_id_not_in_lookup_table'): byid[m['wire_id']]=n
    off,ents=load(b)
    print('T1 message map at file 0x%x, %d entries'%(off,len(ents)))
    seen=set(); report=[]
    def cmp(name,a,path):
        if (name,a) in seen: return
        seen.add((name,a))
        fields,lt=desc(b,a)
        t2={f['tag']:f for f in M[name]['fields']}
        t1={f['tag']:f for f in fields}
        for tag in sorted(set(t2)|set(t1)):
            x=t2.get(tag); y=t1.get(tag)
            if x is None: report.append((path,name,tag,'only in T1',y['ltype'],y['htype'])); continue
            if y is None: report.append((path,name,tag,'only in T2',x['name'],x['type'])); continue
            lab=x['label']
            if not compat(x,y) or lab!=y['htype'] and not(lab=='optional' and y['htype']=='optional'):
                report.append((path,name,tag,'differs',x['name'],x['type'],lab,'T1:',y['ltype'],y['size'],y['htype']))
            if x['type'].startswith('msg:') and 'sub' in y:
                cmp(x['type'][4:],y['sub'],path+'.'+x['name'])
    ids={}
    for t,d,i,a in ents:
        ids.setdefault(i,a)
    for i,a in sorted(ids.items()):
        if i not in byid:
            report.append(('-','?',i,'wire id only in T1')); continue
        cmp(byid[i],a,byid[i])
    for r in report: print(*r)
    return ids,byid
if __name__=='__main__': main()
