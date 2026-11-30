"""Convierte un checkpoint de Spleeter (Deezer, MIT) a un ONNX con una red
U-Net por instrumento. Pesos en float16 con Cast a float32.

Uso: export.py checkpoint salida.onnx vocals,drums,bass,other elu
     export.py checkpoint salida.onnx vocals,accompaniment leaky
(2stems usa LeakyReLU/ReLU; 4stems y 5stems usan ELU)."""
import sys, numpy as np, onnx, tensorflow as tf
from onnx import helper as h, TensorProto as TP, numpy_helper as nh

ckpt, out_path, stems, act = sys.argv[1], sys.argv[2], sys.argv[3].split(","), sys.argv[4]
r = tf.train.load_checkpoint(ckpt)
inits, nodes = [], []

def w(name, arr):
    """Peso float16 + Cast a float32."""
    arr = np.ascontiguousarray(arr)
    inits.append(nh.from_array(arr.astype(np.float16), name + "_h"))
    nodes.append(h.make_node("Cast", [name + "_h"], [name], to=TP.FLOAT))
    return name

def conv_w(tfname):  # TF [kh,kw,in,out] / transpose [kh,kw,out,in] -> ONNX permute(3,2,0,1)
    return r.get_tensor(tfname + "/kernel").transpose(3, 2, 0, 1), r.get_tensor(tfname + "/bias")

def const_i64(name, vals):
    inits.append(nh.from_array(np.array(vals, dtype=np.int64), name))
    return name

pads_same = const_i64("pads_same", [0, 0, 1, 1, 0, 0, 2, 2])  # NCHW: H,W 1 antes / 2 después
crop_starts = const_i64("crop_starts", [1, 1])
crop_ends = const_i64("crop_ends", [-2, -2])
crop_axes = const_i64("crop_axes", [2, 3])

def unet(p, x, conv_ids, deconv_ids, bn_ids):
    def bn(t, i):
        n = f"batch_normalization" + ("" if i == 0 else f"_{i}")
        args = [w(f"{p}bn{i}_{k}", r.get_tensor(f"{n}/{k}")) for k in ["gamma", "beta", "moving_mean", "moving_variance"]]
        o = f"{p}bn{i}_out"
        nodes.append(h.make_node("BatchNormalization", [t] + args, [o], epsilon=1e-3))
        return o
    def conv(t, i, **kw):
        n = "conv2d" + ("" if i == 0 else f"_{i}")
        k, b = conv_w(n)
        o = f"{p}conv{i}_out"
        nodes.append(h.make_node("Conv", [t, w(f"{p}conv{i}_w", k), w(f"{p}conv{i}_b", b)], [o], **kw))
        return o
    def deconv(t, i):
        n = "conv2d_transpose" + ("" if i == 0 else f"_{i}")
        k, b = conv_w(n)
        raw = f"{p}deconv{i}_raw"
        nodes.append(h.make_node("ConvTranspose", [t, w(f"{p}deconv{i}_w", k), w(f"{p}deconv{i}_b", b)], [raw], kernel_shape=[5, 5], strides=[2, 2]))
        crop = f"{p}deconv{i}_crop"
        nodes.append(h.make_node("Slice", [raw, crop_starts, crop_ends, crop_axes], [crop]))
        o = f"{p}deconv{i}_out"
        nodes.append(h.make_node("Elu" if act == "elu" else "Relu", [crop], [o]))
        return o
    t, skips = x, []
    for j in range(6):
        padded = f"{p}pad{j}"
        nodes.append(h.make_node("Pad", [t, pads_same], [padded]))
        c = conv(padded, conv_ids[j], kernel_shape=[5, 5], strides=[2, 2])
        if j == 5:
            t = c
            break
        skips.append(c)
        b = bn(c, bn_ids[j])
        t = f"{p}act{j}"
        if act == "elu":
            nodes.append(h.make_node("Elu", [b], [t], alpha=1.0))
        else:
            nodes.append(h.make_node("LeakyRelu", [b], [t], alpha=0.2))
    # Decodificador: bn_ids[5] (cuello de botella) no se usa en Spleeter.
    for j in range(6):
        u = deconv(t, deconv_ids[j])
        b = bn(u, bn_ids[6 + j])
        if j < 5:
            t = f"{p}merge{j}"
            nodes.append(h.make_node("Concat", [skips[4 - j], b], [t], axis=1))
        else:
            t = b
    k, b = conv_w("conv2d" + f"_{conv_ids[6]}")
    logits = f"{p}mask_logits"
    nodes.append(h.make_node("Conv", [t, w(f"{p}last_w", k), w(f"{p}last_b", b)], [logits], kernel_shape=[4, 4], dilations=[2, 2], pads=[3, 3, 3, 3]))
    sig = f"{p}mask"
    nodes.append(h.make_node("Sigmoid", [logits], [sig]))
    o = f"{p}spectrogram"
    nodes.append(h.make_node("Mul", [sig, x], [o]))
    return o

x = "x"
outs = [
    unet(f"{name}_", x, [7 * i + k for k in range(7)], [6 * i + k for k in range(6)], [12 * i + k for k in range(12)])
    for i, name in enumerate(stems)
]
graph = h.make_graph(
    nodes, f"spleeter_{len(stems)}stems",
    [h.make_tensor_value_info(x, TP.FLOAT, ["N", 2, 512, 1024])],
    [h.make_tensor_value_info(o, TP.FLOAT, ["N", 2, 512, 1024]) for o in outs],
    inits,
)
model = h.make_model(graph, opset_imports=[h.make_opsetid("", 13)], producer_name="accordo-spleeter-export")
model.ir_version = 8
onnx.checker.check_model(model)
onnx.save(model, out_path)
print("ok", out_path)
