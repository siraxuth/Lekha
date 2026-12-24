# Shrink the exported model to 8-bit weights.
import os, numpy as np, onnxruntime as ort
from onnxruntime.quantization import quantize_dynamic, QuantType
for n,ops in (('enc',['MatMul']),('dec',['MatMul','Gather'])):
    quantize_dynamic(f'out/{n}.onnx',f'out/{n}.int8.onnx',weight_type=QuantType.QInt8,op_types_to_quantize=ops,per_channel=(n=='enc'),extra_options={'MatMulConstBOnly':True})
    print(n,os.path.getsize(f'out/{n}.onnx')>>20,os.path.getsize(f'out/{n}.int8.onnx')>>20)
