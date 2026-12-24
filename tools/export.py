# Turn openthaigpt/thai-trocr (cloned to ./thai) into two ONNX files in ./out.
import torch, onnx, numpy as np
from transformers import VisionEncoderDecoderModel, TrOCRProcessor
from onnxruntime.quantization import quantize_dynamic, QuantType
torch.set_num_threads(4)
m=VisionEncoderDecoderModel.from_pretrained('thai',attn_implementation='eager').eval()
m.config.use_cache=False; m.decoder.config.use_cache=False
class Enc(torch.nn.Module):
    def __init__(s,m): super().__init__(); s.e=m.encoder; s.p=getattr(m,'enc_to_dec_proj',None)
    def forward(s,x):
        h=s.e(pixel_values=x).last_hidden_state
        return s.p(h) if s.p is not None else h
class Dec(torch.nn.Module):
    def __init__(s,m): super().__init__(); s.d=m.decoder
    def forward(s,ids,h):
        return s.d(input_ids=ids,encoder_hidden_states=h,use_cache=False).logits[:,-1]
import os; os.makedirs('out',exist_ok=True)
with torch.no_grad():
    e=Enc(m); x=torch.randn(1,3,384,384); h=e(x); print(h.shape, type(m.decoder))
    torch.onnx.export(e,(x,),'out/enc.onnx',input_names=['pixel_values'],output_names=['hidden'],opset_version=17,dynamo=False)
    ids=torch.tensor([[5,10,11,12]])
    torch.onnx.export(Dec(m),(ids.repeat(2,1),h.repeat(2,1,1)),'out/dec.onnx',input_names=['ids','hidden'],output_names=['logits'],opset_version=17,dynamo=False,dynamic_axes={'ids':{0:'b',1:'n'},'hidden':{0:'b'},'logits':{0:'b'}})
for n in ('enc','dec'):
    quantize_dynamic(f'out/{n}.onnx',f'out/{n}.int8.onnx',weight_type=QuantType.QInt8,op_types_to_quantize=['MatMul','Gather'] if n=='dec' else ['MatMul'],extra_options={'MatMulConstBOnly':True})
    print(n,os.path.getsize(f'out/{n}.onnx')>>20,os.path.getsize(f'out/{n}.int8.onnx')>>20)
