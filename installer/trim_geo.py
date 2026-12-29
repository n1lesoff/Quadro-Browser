# Оставляет в геобазах только нужные разделы: вся база весит десятки мегабайт.
import sys
def vi(b,i):
    v=s=0
    while 1:
        x=b[i];i+=1;v|=(x&127)<<s;s+=7
        if x<128:return v,i
def enc(v):
    o=bytearray()
    while v>127:o.append(v&127|128);v>>=7
    o.append(v);return bytes(o)
src,dst,*keep=sys.argv[1:];b=open(src,'rb').read();i=0;out=b''
while i<len(b):
    k,i=vi(b,i);n,i=vi(b,i);e=b[i:i+n];i+=n
    _,j=vi(e,0);m,j=vi(e,j);c=e[j:j+m].decode()
    if c.lower() in keep: out+=enc(k)+enc(n)+e;print(c,n)
open(dst,'wb').write(out)
