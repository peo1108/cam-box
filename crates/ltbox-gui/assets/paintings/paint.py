#!/usr/bin/env python3
"""Paint the two theme backdrops. Needs numpy and Pillow.

    python paint.py night night.jpg    # dark theme
    python paint.py wash wash.jpg      # light theme

The pictures are generated from the code below; nothing is traced or sampled
from an existing artwork. The seeds are fixed, so a rerun gives the same scene.
"""
import sys
import numpy as np
from PIL import Image, ImageFilter
W,H=1920,1320
kind,out=sys.argv[1],sys.argv[2]
K={'night':1.6,'wash':1.2}[kind]  # output pixels per design pixel
rng=np.random.default_rng({'night':11,'wash':5}[kind])
Y,X=np.mgrid[0:H,0:W].astype(np.float32); u,v=X/W,Y/H
hexc=lambda s:np.array([int(s[i:i+2],16) for i in(0,2,4)],np.float32)/255
def noise(sx,sy,oct=4):
    sx,sy=sx*K,sy*K; a=np.zeros((H,W),np.float32); amp=1;tot=0
    for o in range(oct):
        g=rng.random((max(2,int(H/sy*2**o))+2,max(2,int(W/sx*2**o))+2)).astype(np.float32)
        a+=amp*np.asarray(Image.fromarray(g).resize((W,H),Image.BICUBIC)); tot+=amp; amp*=.5
    a/=tot; return (a-a.min())/(a.max()-a.min())
def ramp(t,cols):
    t=np.clip(t,0,1)*(len(cols)-1); i=np.clip(t.astype(int),0,len(cols)-2); f=(t-i)[...,None]
    c=np.stack([hexc(x) for x in cols]); return c[i]*(1-f)+c[i+1]*f
def mix(a,b,m): return a*(1-m[...,None])+b*m[...,None]
ss=lambda a,b,x:(lambda t:t*t*(3-2*t))(np.clip((x-a)/(b-a),0,1))
# ---------- oil: textured strokes laid coarse to fine, then lit as impasto
def stamps(L,Wd,n=3,A=36):
    r=[]
    for k in range(n):
        p=int(L)+6; yy,xx=np.mgrid[0:p,0:p]-p/2
        for a in range(A):
            t=a*np.pi/A; s=xx*np.cos(t)+yy*np.sin(t); q=-xx*np.sin(t)+yy*np.cos(t)
            br=rng.random(int(Wd)+8)*.55+.45
            e=np.clip(1-(np.abs(s)/(L/2))**4,0,1)*np.clip(1-(np.abs(q)/(Wd/2))**4,0,1)
            r.append((e*br[np.clip((q+Wd/2+2).astype(int),0,len(br)-1)]).astype(np.float32))
    return r,A,n
def oil(ref,ang,layers,jit=.05,relief=1.1):
    img=ref.reshape(-1,3).mean(0)*np.ones((H,W,3),np.float32); hgt=np.zeros((H,W),np.float32)
    for L,Wd,N in [(l*.85*K,w*.85*K,int(n*.62)) for l,w,n in layers]:
        st,A,n=stamps(L,Wd); p=st[0].shape[0]
        for x,y in zip(rng.integers(0,W,N),rng.integers(0,H,N)):
            a=int(round((ang[y,x]+rng.normal(0,.13))/np.pi*A))%A
            m=st[rng.integers(n)*A+a]; x0,y0=x-p//2,y-p//2
            sx,sy=max(0,-x0),max(0,-y0); ex,ey=min(p,W-x0),min(p,H-y0)
            mm=m[sy:ey,sx:ex]; c=np.clip(ref[y,x]+rng.normal(0,jit)+rng.normal(0,jit*.55,3),0,1)
            sl=(slice(y0+sy,y0+ey),slice(x0+sx,x0+ex)); k=(mm*.93)[...,None]
            img[sl]=img[sl]*(1-k)+c*k; hgt[sl]=hgt[sl]*(1-mm)+mm*(.6+.4*rng.random())
    gy,gx=np.gradient((hgt*2+np.roll(hgt,1,0)+np.roll(hgt,-1,0)+np.roll(hgt,1,1)+np.roll(hgt,-1,1))/6)
    return np.clip(img+(-(gx+gy)*relief*.22*K)[...,None],0,1)
def night():
    n=noise(420,260); ref=ramp(.75*n+.25*(1-v),['0f1f4d','1b3a7a','2a5a9f','3f7fb5','23508f','152c66'])
    ax=np.ones((H,W),np.float32); ay=.25*np.sin(X/(190*K)+1)
    for cx,cy,r,s in [(.60,.27,.20,1),(.36,.16,.13,-1),(.86,.52,.15,-1)]:
        dx,dy=(X-cx*W),(Y-cy*H); d=np.hypot(dx,dy)/(r*W); w=3.2*np.exp(-(d/.75)**2)
        ax+=w*s*-dy/(d*r*W+1); ay+=w*s*dx/(d*r*W+1)
        ref=mix(ref,np.ones_like(ref)*hexc('9cc6d8'),.62*np.exp(-(d/.8)**2)*(.5+.5*np.sin(d*17+np.arctan2(dy,dx)*2*s)))
    for cx,cy,r in [(.91,.14,.058),(.74,.09,.024),(.50,.07,.02),(.23,.10,.028),(.12,.27,.022),(.44,.40,.018),(.76,.38,.02),(.97,.36,.022),(.03,.10,.024)]:
        dx,dy=(X-cx*W),(Y-cy*H); d=np.hypot(dx,dy)/(r*W); w=6*np.exp(-(d/1.8)**2)
        ax=ax*(1-np.clip(w,0,1))-w*dy/(d*r*W+1); ay=ay*(1-np.clip(w,0,1))+w*dx/(d*r*W+1)
        ref=mix(ref,np.ones_like(ref)*hexc('e9c65a'),.85*np.exp(-(d/1.25)**2)*(.72+.28*np.cos(d*9))); ref=mix(ref,np.ones_like(ref)*hexc('fff0b0'),ss(.75,.4,d))
    for base,amp,c1,c2 in [(.80,.05,'27508a','4b7fa8'),(.87,.045,'1b3b5f','3f7a72'),(.94,.03,'11263f','2f5d4f')]:
        ridge=base+amp*np.sin(u*7+base*30)+.02*np.sin(u*19+base*11); m=ss(-.004,.004,v-ridge)
        ref=mix(ref,ramp(noise(200,60),[c1,c2]),m); s=amp*7*np.cos(u*7+base*30)*H/W
        ax=ax*(1-m)+m; ay=ay*(1-m)+m*s
    for _ in range(46):
        cx,cy=rng.uniform(.18,.98),rng.uniform(.885,.975); ref=mix(ref,np.ones_like(ref)*hexc('f2b84b'),.95*ss(1.2,.6,((u-cx)/.0032)**2+((v-cy)/.0048)**2))
    return oil(ref,np.arctan2(ay,ax),[(84,17,3400),(46,9,10500),(23,5,19000)],.035,1.3)
def wash():
    paper=np.ones((H,W,3),np.float32)*hexc('fbf6ec'); g=noise(7,7,2); img=paper.copy()
    def lay(mask,col,k):
        nonlocal img
        M=Image.fromarray((np.clip(mask,0,1)*255).astype(np.uint8)); soft=np.asarray(M.filter(ImageFilter.GaussianBlur(2*K)),np.float32)/255
        edge=np.clip(soft-np.asarray(M.filter(ImageFilter.GaussianBlur(9*K)),np.float32)/255,0,1)
        dens=soft*k*(.45+.85*noise(330,240))*(.88+.24*g)+edge*k*.95
        img=img*(1-dens[...,None]*(1-hexc(col)))
    w1,w2=noise(260,260)-.5,noise(70,70)-.5
    for cx,cy,rx,ry,c,k in [(.92,.12,.24,.22,'f2a48c',.6),(.70,.03,.26,.12,'f6cf9a',.55),(.10,.08,.25,.17,'8fb3d9',.6),(.40,.00,.24,.10,'b9b4dd',.5)]:
        d=np.hypot((u-cx)/rx,(v-cy)/ry)+w1*1.1+w2*.25; lay(ss(1.05,.55,d),c,k)
    d=np.hypot((X-.82*W),(Y-.21*H))/(58*K)+w2*.12; lay(ss(1.03,.97,d),'e2593f',.85)
    for i,(b,a,c,k) in enumerate([(.62,.10,'a9bfdc',.55),(.71,.10,'7fa3c4',.62),(.80,.085,'5a86a8',.7),(.89,.06,'3d6480',.8)]):
        r=b-a*(noise(300-40*i,5000,5)[0][None,:]-.42)*1.9; m=ss(-.0015,.0015,v-r); fade=1-.80*ss(.0,.17,v-r); lay(m*fade,c,k)
    for _ in range(55):
        cx,cy=(rng.choice([rng.uniform(.0,.3),rng.uniform(.7,1.)]),rng.uniform(.0,1.)); r=(rng.gamma(1.4,1.7)+.8)*K
        x0,x1,y0,y1=[int(np.clip(q,0,l)) for q,l in((cx*W-18,W),(cx*W+18,W),(cy*H-18,H),(cy*H+18,H))]
        mm=np.clip(r+.5-np.hypot(X[y0:y1,x0:x1]-cx*W,Y[y0:y1,x0:x1]-cy*H),0,1)*.5
        img[y0:y1,x0:x1]*=1-mm[...,None]*(1-hexc(['e2593f','3a4e8c','5a86a8'][rng.integers(3)]))
    return np.clip(img*(.965+.05*g[...,None]),0,1)
Image.fromarray((globals()[kind]()*255).astype(np.uint8)).save(out,quality=90)
