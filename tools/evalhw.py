# Compare fp32 and int8 on text drawn with handwriting-style fonts, jittered.
import numpy as np, onnxruntime as ort, sys, time, json
from PIL import Image, ImageDraw, ImageFont
from transformers import AutoTokenizer
F=__import__('os').path.join(__import__('os').path.dirname(__file__),'../assets/fonts/')
tok=AutoTokenizer.from_pretrained('thai')
lines=['สวัสดีครับ วันนี้เรียนฟิสิกส์','แรงเท่ากับมวลคูณความเร่ง','การประชุมวันจันทร์เวลาเก้าโมง','Hello world from Lekha','ผู้ใหญ่บ้านซื้อน้ำปลา 3 ขวด','Newton second law','โน้ตวิชาคณิตศาสตร์บทที่ 5','อย่าลืมส่งการบ้านพรุ่งนี้']
def img(t,f,sz=64):
    ft=ImageFont.truetype(F+f,sz,layout_engine=ImageFont.Layout.RAQM if __import__('PIL.features',fromlist=['x']).check('raqm') else None); b=ft.getbbox(t)
    im=Image.new('RGB',(b[2]-b[0]+40,b[3]-b[1]+40),'white'); ImageDraw.Draw(im).text((20-b[0],20-b[1]),t,font=ft,fill='black'); return im
def pre(im): 
    a=np.asarray(im.resize((384,384),Image.BILINEAR),np.float32)/255; return ((a-.5)/.5).transpose(2,0,1)[None]
def dist(a,b):
    d=list(range(len(b)+1))
    for i,x in enumerate(a):
        p,d[0]=d[0],i+1
        for j,y in enumerate(b): p,d[j+1]=d[j+1],min(d[j+1]+1,d[j]+1,p+(x!=y))
    return d[-1]
o=ort.SessionOptions(); o.intra_op_num_threads=4
for s in ('','.int8'):
    e=ort.InferenceSession(f'out/enc{s}.onnx',o); d=ort.InferenceSession(f'out/dec{s}.onnx',o); err=tot=0; t0=time.time(); out=[]
    for i,l in enumerate(lines):
        f=['Mali-Regular.ttf','Itim-Regular.ttf','Sriracha-Regular.ttf'][i%3]
        h=e.run(None,{'pixel_values':pre(img(l,f))})[0]; ids=[5]
        while len(ids)<64:
            n=int(d.run(None,{'ids':np.array([ids]),'hidden':h})[0][0].argmax())
            if n==6: break
            ids.append(n)
        r=tok.decode(ids[1:],skip_special_tokens=True).strip(); out.append(r); err+=dist(r,l); tot+=len(l)
    print(s or 'fp32','CER %.3f'%(err/tot),'%.2fs/line'%((time.time()-t0)/len(lines)),*out,sep='\n  ')
