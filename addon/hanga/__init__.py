# SPDX-License-Identifier: GPL-3.0-or-later
"""Hanga: 場面を版に彫り、和紙に摺り重ねる Blender のレンダーエンジン。"""

import atexit
import os
import shutil
import stat
import struct
import subprocess
import tempfile
import threading
import time

import bpy
import gpu
import numpy as np
from bpy.props import BoolProperty, BoolVectorProperty, EnumProperty, FloatProperty, FloatVectorProperty, IntProperty, PointerProperty, StringProperty
from bpy_extras.io_utils import ExportHelper
from gpu_extras.presets import draw_texture_2d

BIN = os.path.join(os.path.dirname(__file__), "bin", "hanga")

# 江戸の絵具。並びは src/ink.rs の pigment と同じ
INKS = [
    ("SUMI", "墨", "主版の線に使う黒"),
    ("USUZUMI", "薄墨", "水で薄めた墨。夜や影に"),
    ("BERO", "ベロ藍", "プルシアンブルー。澄んだ濃い青。江戸の後期から"),
    ("AI", "本藍", "蓼藍の藍。灰みのある落ち着いた青"),
    ("TSUYUKUSA", "露草", "露草の花の青。紫がかった明るい青で、褪せやすい"),
    ("BENI", "紅", "紅花の赤。透けた桃色から赤。褪せやすい"),
    ("SUOU", "蘇芳", "蘇芳の木の赤。紫みがある"),
    ("TAN", "丹", "鉛丹の橙。下を隠す"),
    ("SHU", "朱", "辰砂の赤。下を隠す。版画では珍しい"),
    ("BENGARA", "紅殻", "酸化鉄の赤茶。下を隠す"),
    ("SEKIO", "石黄", "硫化砒素のさえた黄。下を隠す。藍と重ねて緑に"),
    ("UKON", "鬱金", "鬱金の根の透けた黄"),
    ("TOUOU", "藤黄", "赤みのある透けた黄"),
    ("OUDO", "黄土", "土の黄"),
    ("GOFUN", "胡粉", "貝殻の白。下を隠す"),
]
INK_NO = {k[0]: i for i, k in enumerate(INKS)}
# 版の番号ごとの (絵具, 濃さ)。0 が主版
RECIPES = {
    "YUU": [("SUMI", 1.0), ("BERO", 0.62), ("BENI", 0.95), ("OUDO", 0.85), ("BERO", 2.1)],
    "MEIWA": [("SUMI", 0.8), ("TSUYUKUSA", 0.8), ("BENI", 0.7), ("UKON", 0.8), ("AI", 1.4)],
    "TENPO": [("SUMI", 1.0), ("BERO", 0.6), ("BENI", 1.2), ("SEKIO", 0.8), ("BERO", 2.4)],
    "TSUCHI": [("SUMI", 1.0), ("AI", 0.7), ("BENGARA", 0.8), ("OUDO", 0.9), ("AI", 2.2)],
    "TAN": [("SUMI", 1.0), ("AI", 0.6), ("TAN", 0.8), ("UKON", 0.9), ("USUZUMI", 1.3)],
    "AIZURI": [("BERO", 4.5), ("BERO", 0.55), ("BERO", 0.22), ("BERO", 0.28), ("BERO", 2.1)],
    "YORU": [("SUMI", 1.0), ("BERO", 1.5), ("USUZUMI", 1.5), ("OUDO", 0.7), ("BERO", 3.4)],
}
SKY_NO = {"PAPER": 0, "YUU": 1, "HIRU": 2, "YORU": 3}
BOKASHI_NO = {"NONE": 0, "TOP": 1, "BOTTOM": 2, "AUTO": 3}
KATANA_NO = {"AUTO": 0, "MARU": 1, "SANKAKU": 2, "HIRA": 3}
SHITSU_NO = {"SEN": 0, "HA": 1, "KIHADA": 2, "ISHI": 3, "HARIBA": 4}
HORISEN_NO = {"NONE": 0, "ALONG": 1, "AROUND": 2, "AUTO": 3}


def apply_recipe(self, _context):
    for i, (ink, amount) in enumerate(RECIPES.get(self.recipe, [])):
        setattr(self, f"ink{i}", ink)
        setattr(self, f"amount{i}", amount)


FORCE = "ばれんで摺る力。弱いと紙の山と木目だけに付いてかすれ、強いとむらなく濃く、ばれんの筋が残る"


class HangaScene(bpy.types.PropertyGroup):
    sakufu: EnumProperty(
        name="作風",
        items=[
            ("NISHIKIE", "錦絵", "主版 1 枚と色版 4 枚で摺る、色の浮世絵"),
            ("SHIRO", "白黒の木版", "真っ黒な板 1 枚から、光の当たる所だけを彫り起こす"),
        ],
        default="NISHIKIE",
    )
    haba: FloatProperty(name="刀の幅 (mm)", description="丸刀の彫り跡の間隔。三角刀と平刀も、これに合わせて変わる。小さいほど細かい絵になる", default=1.15, min=0.5, soft_max=4.0, max=10.0)
    kuro: FloatProperty(name="黒の量", description="彫らずに残す黒の多さ。場面の明るさによらず、絵全体がこの量に近づくように自動で合わせる", default=0.4, min=0.0, max=1.0)
    kage_akarusa: FloatProperty(name="影の中の明るさ", description="光の届かない所を、空の開けた方からの弱い光でどれだけ彫るか。0 なら影は真っ黒", default=0.16, min=0.0, max=1.0)
    kyojaku: FloatProperty(name="強弱", description="広い面に、彫り残した黒と、さらった白のまとまりを作る強さ。屋根や山のように傾いた面では、弱く付ける。0 なら同じ調子で彫る", default=0.7, min=0.0, max=1.5)
    taihi: FloatProperty(name="明暗の対比", description="暗い物の後ろを明るく、明るい物の後ろを暗く彫って、形を立てる強さ", default=0.7, min=0.0, max=1.0)
    suji: FloatProperty(name="光の筋", description="空に見える日や月（自分で光る素材）から、放射状に彫る強さ。空が「紙のまま」では効かない", default=0.7, min=0.0, max=1.0)
    arasa: FloatProperty(name="手前の荒さ", description="手前の物を大きな刀で荒く、奥の物を細かく彫る強さ。明るい空の下では奥ほど淡く、夜は奥ほど闇に沈める。0 なら、どこも同じ", default=0.7, min=0.0, max=2.0)
    recipe: EnumProperty(
        name="摺り",
        description="版ごとの絵具の組み合わせ。選ぶと、下の絵具と濃さが入れ替わる",
        items=[
            ("YUU", "夕", "ベロ藍・紅・黄土"),
            ("MEIWA", "明和ごのみ", "露草・紅・鬱金・本藍。やわらかい初期の錦絵ふう"),
            ("TENPO", "天保ごのみ", "ベロ藍・紅・石黄。澄んだ風景版画ふう"),
            ("TSUCHI", "土の色", "本藍・紅殻・黄土。渋い色"),
            ("TAN", "丹", "丹・鬱金・本藍・薄墨"),
            ("AIZURI", "藍摺り", "すべての版を藍の濃淡で摺る"),
            ("YORU", "夜", "濃い藍と薄墨"),
        ],
        default="YUU",
        update=apply_recipe,
    )
    ink0: EnumProperty(name="主版", items=INKS, default="SUMI")
    ink1: EnumProperty(name="色版 1", items=INKS, default="BERO")
    ink2: EnumProperty(name="色版 2", items=INKS, default="BENI")
    ink3: EnumProperty(name="色版 3", items=INKS, default="OUDO")
    ink4: EnumProperty(name="色版 4", items=INKS, default="BERO")
    amount0: FloatProperty(name="濃さ", default=1.0, min=0.05, soft_max=5.0, max=20.0)
    amount1: FloatProperty(name="濃さ", default=0.62, min=0.05, soft_max=5.0, max=20.0)
    amount2: FloatProperty(name="濃さ", default=0.95, min=0.05, soft_max=5.0, max=20.0)
    amount3: FloatProperty(name="濃さ", default=0.85, min=0.05, soft_max=5.0, max=20.0)
    amount4: FloatProperty(name="濃さ", default=2.1, min=0.05, soft_max=5.0, max=20.0)
    force0: FloatProperty(name="力", description=FORCE, default=1.0, min=0.05, max=2.0)
    force1: FloatProperty(name="力", description=FORCE, default=1.0, min=0.05, max=2.0)
    force2: FloatProperty(name="力", description=FORCE, default=1.0, min=0.05, max=2.0)
    force3: FloatProperty(name="力", description=FORCE, default=1.0, min=0.05, max=2.0)
    force4: FloatProperty(name="力", description=FORCE, default=1.0, min=0.05, max=2.0)
    mura: FloatProperty(name="力の強弱", description="1 枚の版の中で、摺る力がゆっくり変わる大きさ", default=0.3, min=0.0, max=1.0)
    maisu: IntProperty(name="何枚目の摺り", description="同じ版木で何枚目に摺った絵か。1 は彫りたての初摺り。増えるほど細い線が欠け、線が太り、面がかすれ、版ずれも増える", default=1, min=1, max=10000)
    chigai: FloatProperty(name="1 枚ごとの違い", description="枚数を変えたときの、版ずれ・絵具の量・力加減・ばれんの跡・ぼかしの幅・紙の目のばらつき。0 なら、どの紙も 1 枚目と同じ手つきで摺る", default=1.0, min=0.0, max=2.0)
    furubi: FloatProperty(name="版木の古び", description="しまっておいた年月による版木の傷み。木目に沿った割れ、虫食い、縁の朽ちが、同じ場所から育つ。摺った枚数による減りとは別。0 なら傷まない", default=0.0, min=0.0, max=1.0)
    kijun_on: BoolProperty(name="明暗の基準を固定", description="「このコマの明暗にそろえる」で決めた基準で、どのコマも彫る。動いていない所まで彫り直されるのを減らす。固定している間は「黒の量」は効かない", default=False)
    kijun: FloatVectorProperty(size=6, options={"HIDDEN"})
    sky: EnumProperty(
        name="空",
        items=[
            ("PAPER", "紙のまま", "空には何も摺らない"),
            ("YUU", "夕", "上は一文字ぼかし、地平線に紅のぼかし"),
            ("HIRU", "昼", "上は一文字ぼかし、下へ薄れる藍"),
            ("YORU", "夜", "藍を 2 度摺りする"),
        ],
        default="YUU",
    )
    paper: FloatProperty(name="紙の横幅 (mm)", description="線の太さや木目の細かさは、この幅の紙での実寸で決まる", default=390.0, min=60.0, max=2000.0)
    margin: FloatProperty(name="余白 (mm)", default=13.0, min=0.0, max=100.0)
    line: FloatProperty(name="線の太さ", default=1.0, min=0.2, max=4.0)
    yokuyo: FloatProperty(name="線の抑揚", description="筆の入り・太り・抜きの強さ。0 なら太さのそろった線", default=1.0, min=0.0, max=1.5)
    hoso: FloatProperty(name="線 1 本にする細さ (mm)", description="紙の上でこれより細く、長い物は、輪郭を彫らずに墨の線 1 本にする。0 なら使わない", default=0.9, min=0.0, max=5.0)
    iro: FloatProperty(name="色を分ける", description="となり合う広い面が同じ色にならないように、絵全体で色版を割り振る強さ。0 なら素材ごとに近い色を選ぶ", default=1.0, min=0.0, max=2.0)
    boka: FloatProperty(name="自動のぼかし", description="地面の手前を濃くし、遠くの山の裾をかすませる強さ。素材ごとにも切れる", default=1.0, min=0.0, max=1.0)
    kage: EnumProperty(
        name="落ちる影",
        description="サンの光をさえぎる物の影を、陰の版に彫る。素材の「陰の版を重ねる」を切った物には落ちない",
        items=[
            ("AUTO", "自動", "サンがあれば彫る。絵の大半が影になるときは彫らない"),
            ("ON", "彫る", "サンがなければ、カメラの左上からの光で彫る"),
            ("OFF", "彫らない", ""),
        ],
        default="AUTO",
    )
    sen: FloatProperty(name="彫り線の量", description="面の丸みに沿う線の密さ。どの物に彫るかは、素材ごとに選ぶ。0 なら彫らない", default=1.0, min=0.0, max=2.5)
    enkin: FloatProperty(name="浮世絵の遠近", description="手前の物を大きく、遠くの物を小さく、山を高くする強さ。触れ合う物は 1 つの組として、足元を動かさずに大きさを変える。0 なら場面のまま", default=0.0, min=0.0, max=1.5)
    kasumi: IntProperty(name="霞", description="端の丸い、横にたなびく霞（すやり霞）の段の数。手前の物の後ろ、奥の物の前に入る。0 なら出さない", default=0, min=0, max=4)
    kasumi_futosa: FloatProperty(name="霞の太さ", default=1.0, min=0.3, max=3.0)
    kasumi_oku: FloatProperty(name="霞の奥行き", description="カメラからこの距離に最初の霞を立てる。0 なら、物と物の間がいちばん空いた所に立てる", default=0.0, min=0.0, soft_max=1000.0, subtype="DISTANCE")
    kasumi_katachi: IntProperty(name="霞の形", description="数を変えると、霞の伸び方が変わる", default=0, min=0, max=999)
    crease: FloatProperty(name="折れ目の角度", description="これより鋭く折れた所に線を彫る", default=0.7, min=0.05, max=3.14, subtype="ANGLE")
    grain: FloatProperty(name="木目", default=1.0, min=0.0, max=2.0)
    baren: FloatProperty(name="ばれん", default=1.0, min=0.0, max=2.0)
    fiber: FloatProperty(name="紙の目", default=1.0, min=0.0, max=2.0)
    zure: FloatProperty(name="版ずれ", default=1.0, min=0.0, max=10.0)
    plates_dir: StringProperty(name="版を書き出す先", description="空でなければ、版 5 枚と、摺り重ねる途中の絵を PNG で書く", subtype="DIR_PATH")


class HangaMaterial(bpy.types.PropertyGroup):
    auto: BoolProperty(name="色から版を選ぶ", description="素材の色にいちばん近く摺れる版の組み合わせを選ぶ", default=True)
    plates: BoolVectorProperty(name="彫る版", size=4)
    line: BoolProperty(name="輪郭を彫る", default=True)
    shade: BoolProperty(name="陰の版を重ねる", description="サンの光と反対を向いた所に、もう 1 版重ねる。日や灯りのように自分で強く光る素材には、入れてあっても重ねない", default=True)
    bokashi: EnumProperty(
        name="ぼかし",
        items=[
            ("AUTO", "自動", "広い地面と、遠くの大きな物に付ける", 3),
            ("NONE", "なし", "", 0),
            ("TOP", "上が濃い", "", 1),
            ("BOTTOM", "下が濃い", "", 2),
        ],
        default="AUTO",
    )
    sukeru: EnumProperty(
        name="裏を透かす",
        description="障子紙のように、3 cm までのすぐ裏にある物を透かして見せる",
        items=[("AUTO", "自動", "半透明 BSDF を使った、平らで広い物だけを透かす"), ("ON", "透かす", ""), ("OFF", "透かさない", "")],
        default="AUTO",
    )
    horisen: EnumProperty(
        name="彫り線",
        description="面の丸みに沿って流れる墨の線を彫る",
        items=[
            ("AUTO", "自動", "遠くの山のような、大きな物だけに彫る", 3),
            ("NONE", "なし", "", 0),
            ("ALONG", "形に沿う", "山や布は上から下へ、幹や竿のように長い物は軸の向きへ流れる", 1),
            ("AROUND", "軸を巻く", "幹や桶の丸みに沿って、軸のまわりを回る", 2),
        ],
        default="AUTO",
    )
    katana: EnumProperty(
        name="刀",
        description="白黒の木版で使う刀",
        items=[
            ("AUTO", "自動", "柱のような細長い物と細かい葉は三角刀、障子紙と光る物は平刀、ほかは丸刀"),
            ("MARU", "丸刀", "丸く入って細く抜ける、ふつうの彫り跡"),
            ("SANKAKU", "三角刀", "細く鋭い、長い線"),
            ("HIRA", "平刀", "幅の広い、四角い跡"),
        ],
        default="AUTO",
    )
    shitsukan: EnumProperty(
        name="質感",
        description="白黒の木版で、何でできているかを彫り跡で見せる。「線」のほかを選ぶと、「刀」は使わない",
        items=[
            ("SEN", "線", "面の流れに沿う線で彫る"),
            ("HA", "葉", "茂った木の葉。小さな葉の形の彫り跡を、枝のかたまりごとに開いて並べる"),
            ("HARIBA", "針葉", "杉や松の葉。細く鋭い彫り跡を、枝先へ垂らして並べる"),
            ("KIHADA", "木肌", "木の幹。縦に割れた皮を彫り残す"),
            ("ISHI", "石", "石や岩。ノミで突いたような、ごく短い彫り跡を散らす"),
        ],
        default="SEN",
    )
    nami: BoolProperty(name="波を彫る", description="水面の素材に使う。波の高さに沿って流れる線を彫り、線の片側を紙の白で残す。水面には、波の形の付いたメッシュを使う", default=False)
    nami_kan: FloatProperty(
        name="線の間隔",
        description="線 1 本ごとの高さの差。0 なら、波の高さから自動で決める。動画では、0 より大きい値にすると、途中で線がずれない",
        default=0.0, min=0.0, soft_max=1.0, precision=3, subtype="DISTANCE",
    )
    nami_futosa: FloatProperty(name="線の太さ", description="波の線の太さ。0 なら線を彫らない", default=1.0, min=0.0, max=4.0, soft_max=2.0)
    nami_tani: FloatProperty(name="谷の藍", description="波の谷を、濃い藍の面にする広さ", default=0.33, min=0.0, max=1.0)
    nami_itadaki: FloatProperty(name="頂の白", description="波の山の上を、紙の白で残す広さ", default=0.10, min=0.0, max=1.0)


def shape_changed(_self, _context):
    for p in PREVIEWS:
        p.geo_dirty = True
    redraw_views()


class HangaObject(bpy.types.PropertyGroup):
    fukinuki: BoolProperty(name="屋根を外す", description="この物の下にある部屋を、屋根を外して上から見せる。この物の範囲に真ん中が入る物を、同じ高さで切る", default=False, update=shape_changed)
    fukinuki_takasa: FloatProperty(name="切る高さ", description="足元からこの高さより上を切り取る。0 なら、屋根だけの物は軒の下端、家ぜんたいが 1 つの物なら 2.1 m", default=0.0, min=0.0, soft_max=10.0, subtype="DISTANCE", update=shape_changed)


def mean(colors):
    colors = [c for c in colors if c is not None]
    return tuple(sum(v) / len(colors) for v in zip(*colors)) if colors else None


def image_mean(image):
    """画像の平均の色（線形）。大きな画像は、とびとびに見る"""
    n = len(image.pixels)
    if n == 0 or image.channels < 3:
        return None
    px = np.empty(n, np.float32)
    image.pixels.foreach_get(px)
    px = px.reshape(-1, image.channels)
    px = px[:: max(1, len(px) // 65536)]
    c = px[:, :3]
    if image.colorspace_settings.name == "sRGB":
        c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    if image.channels == 4 and px[:, 3].max() > 0:
        return tuple(np.average(c, axis=0, weights=px[:, 3]).tolist())
    return tuple(c.mean(axis=0).tolist())


def socket_color(sock, depth=0):
    """つながったノードをさかのぼって、おおよその代表の色を求める。分からなければ None"""
    if not sock.is_linked:
        return tuple(sock.default_value)[:3] if sock.type == "RGBA" else None
    n = sock.links[0].from_node
    if depth > 12:
        return None
    if n.type == "TEX_IMAGE":
        return image_mean(n.image) if n.image else None
    if n.type == "VALTORGB":
        return mean([tuple(e.color)[:3] for e in n.color_ramp.elements])
    if n.type == "RGB":
        return tuple(n.outputs[0].default_value)[:3]
    if n.type == "GROUP" and n.node_tree:
        out = next((g for g in n.node_tree.nodes if g.type == "GROUP_OUTPUT"), None)
        s = next((i for i in out.inputs if i.identifier == sock.links[0].from_socket.identifier), None) if out else None
        c = socket_color(s, depth + 1) if s else None
        if c is not None:
            return c
    # 混ぜるノードなどは、入ってくる色の平均で代える
    return mean([socket_color(i, depth + 1) for i in n.inputs if i.type == "RGBA" and i.enabled])


def base_color(mat):
    """素材の色。ノードから求められなければ、ビューポート表示の色を使う"""
    if mat.node_tree:
        for n in mat.node_tree.nodes:
            name = {"BSDF_PRINCIPLED": "Base Color", "BSDF_DIFFUSE": "Color", "EMISSION": "Color"}.get(n.type)
            c = socket_color(n.inputs[name]) if name else None
            if c is not None:
                return c
    return tuple(mat.diffuse_color)[:3]


# この長さ（m）までの影は、枠の外の物からも落とす
SHADOW = 100.0

# カメラの座標（右・上・手前）を、右・奥・上に並べ替える
SWAP = np.array([[1, 0, 0, 0], [0, 0, -1, 0], [0, 1, 0, 0], [0, 0, 0, 1]], np.float64)


def material_bytes(m):
    """素材 1 つ分。m は評価後の素材か None"""
    if m is None:
        return struct.pack("<3f7If3I4f", 0.8, 0.8, 0.8, 1, 0, 1, 1, 3, 0, 3, 0.0, 0, 0, 0, 0.0, 0.0, 0.0, 0.0)
    return struct.pack("<3f", *base_color(m)) + plate_bytes(m.original)


def plate_bytes(m):
    h = m.hanga
    mask = sum(1 << i for i, on in enumerate(h.plates) if on)
    # 自動では、光を通す素材（半透明 BSDF）のうち、平らで広い物だけを透かす
    thin = m.node_tree and any(n.type == "BSDF_TRANSLUCENT" for n in m.node_tree.nodes)
    sukeru = {"AUTO": 2 if thin else 0, "ON": 1, "OFF": 0}[h.sukeru]
    nami = struct.pack("<I4f", h.nami, h.nami_kan, h.nami_futosa, h.nami_tani, h.nami_itadaki)
    return struct.pack("<7If2I", h.auto, mask, h.line, h.shade, BOKASHI_NO[h.bokashi], sukeru, HORISEN_NO[h.horisen], glow(m), KATANA_NO[h.katana], SHITSU_NO[h.shitsukan]) + nami


def luminance(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def glow(m):
    """素材が自分で光る強さ。照らされた面の明るさ（W/m²）と比べられるようにする"""
    out = 0.0
    for n in m.node_tree.nodes if m.node_tree else ():
        if n.type == "EMISSION" and n.outputs[0].is_linked:
            c, k = n.inputs["Color"], n.inputs["Strength"].default_value
        elif n.type == "BSDF_PRINCIPLED" and "Emission Strength" in n.inputs:
            c, k = n.inputs["Emission Color"], n.inputs["Emission Strength"].default_value
        else:
            continue
        out = max(out, luminance(socket_color(c) or (1.0, 1.0, 1.0)) * k)
    return out * np.pi


LIGHT_NO = {"POINT": 0, "SUN": 1, "AREA": 2, "SPOT": 3}


def read_light(mw, d):
    """光 1 つ: (種類, 位置か光の来る向き, 照らす向き, 1 m 先での強さ, 大きさ, スポットの外と内の余弦)。座標はワールド"""
    m = np.array(mw, np.float64)
    back = m[:3, 2] / max(np.linalg.norm(m[:3, 2]), 1e-9)
    e = d.energy * 2.0 ** getattr(d, "exposure", 0.0) * luminance(d.color)
    co = ci = -1.0
    if d.type == "SUN":
        return 1, back, -back, e, float(np.tan(d.angle / 2)), co, ci
    size = getattr(d, "shadow_soft_size", 0.0)
    if d.type == "AREA":
        size = (d.size + (d.size_y if d.shape in {"RECTANGLE", "ELLIPSE"} else d.size)) / 4
        e /= np.pi
    else:
        e /= 4 * np.pi
    if d.type == "SPOT":
        co = float(np.cos(d.spot_size / 2))
        ci = co + (1.0 - co) * d.spot_blend
    return LIGHT_NO[d.type], m[:3, 3], -back, e, size, co, ci


def light_bytes(view, lights):
    out = struct.pack("<I", len(lights))
    for kind, p, n, e, r, co, ci in lights:
        q = view[:3, :3] @ p + (0.0 if kind == 1 else view[:3, 3])
        out += struct.pack("<I10f", kind, *q, *(view[:3, :3] @ n), e, r, co, ci)
    return out


def cut_plan(depsgraph):
    """吹抜屋台: 屋根を外す所の並び。(東西南北の範囲, 切る高さ, 外す物) をワールドの座標で返す"""
    marks, boxes = [], []
    for inst in depsgraph.object_instances:
        ob = inst.object
        if not inst.show_self or ob.type not in {"MESH", "CURVE", "SURFACE", "FONT", "META"}:
            continue
        mw = np.array(inst.matrix_world, np.float64)
        c = np.array(ob.bound_box, np.float64) @ mw[:3, :3].T + mw[:3, 3]
        lo, hi = c.min(axis=0), c.max(axis=0)
        boxes.append((lo, hi))
        h = ob.original.hanga
        if h.fukinuki:
            marks.append((lo, hi, h.fukinuki_takasa, ob.original.session_uid))
    out = []
    for lo, hi, tall, uid in marks:
        # 屋根の下にある物の、いちばん低い足元。地面のように屋根より広い物は数えない
        under = [a[2] for a, b in boxes if ((a + b)[:2] / 2 >= lo[:2]).all() and ((a + b)[:2] / 2 <= hi[:2]).all() and ((b - a)[:2] <= (hi - lo)[:2] * 1.05).all()]
        base = min(under, default=lo[2])
        if tall > 0.0:
            z = base + tall
        elif lo[2] > base + 0.35 * (hi[2] - base):
            z = lo[2]  # 屋根だけの物なら、軒の下端
        else:
            z = base + min(2.1, 0.6 * (hi[2] - base))
        out.append((lo[:2], hi[:2], z, uid))
    return out


def cut_above(p, n, z, limit):
    """三角形（角ごとの位置 p と法線 n、高さ z）の、limit より上を切り取る。残りと、もとの三角形の番号を返す"""
    inside = z <= limit
    k = inside.sum(axis=1)
    P, N, I = [p[k == 3]], [n[k == 3]], [np.flatnonzero(k == 3)]

    def edge(t, a, b):
        # となりの三角形と 1 ビットまで同じ点になるように、いつも残る側の角から測る
        s = inside[t, a]
        a, b = np.where(s, a, b), np.where(s, b, a)
        za, zb = z[t, a], z[t, b]
        u = ((limit - za) / (zb - za))[:, None]
        return p[t, a] + (p[t, b] - p[t, a]) * u, n[t, a] + (n[t, b] - n[t, a]) * u

    for one, count in ((True, 1), (False, 2)):
        t = np.flatnonzero(k == count)
        if len(t) == 0:
            continue
        # ひとつだけ反対側にある角から数える
        a = np.argmax(inside[t] == one, axis=1)
        b, c = (a + 1) % 3, (a + 2) % 3
        (pb, nb), (pc, nc) = edge(t, a, b), edge(t, a, c)
        pa, na, p1, n1, p2, n2 = p[t, a], n[t, a], p[t, b], n[t, b], p[t, c], n[t, c]
        tris = [((pa, pb, pc), (na, nb, nc))] if one else [((pb, p1, p2), (nb, n1, n2)), ((pb, p2, pc), (nb, n2, nc))]
        for q, m in tris:
            P.append(np.stack(q, axis=1))
            N.append(np.stack(m, axis=1))
            I.append(t)
    return np.concatenate(P), np.concatenate(N), np.concatenate(I)


def gather(depsgraph, view, cache, keep):
    """場面の形を view の座標で集める。keep(インスタンス, 物, 行列) が偽の物は省く。
    返すのは、形のバイト列の並び、素材（評価後。None もある）、サンの向き（ワールド）、光の並び"""
    mats, mat_no = [], {}

    def material(m):
        key = m.original.as_pointer() if m else 0
        if key not in mat_no:
            mat_no[key] = len(mats)
            mats.append(m)
        return mat_no[key]

    pos, nor, tri_mat, tri_obj, strokes = [], [], [], [], []
    sun, lights, cuts = None, [], cut_plan(depsgraph)
    for no, inst in enumerate(depsgraph.object_instances):
        ob = inst.object
        if ob.type == "LIGHT" and ob.data.type == "SUN" and sun is None:
            sun = np.array(inst.matrix_world, np.float64)[:3, 2]
        if ob.type == "LIGHT" and ob.data.type in LIGHT_NO and ob.data.energy > 0.0:
            lights.append(read_light(inst.matrix_world, ob.data))
        if not inst.show_self or ob.type not in {"MESH", "CURVE", "SURFACE", "FONT", "META", "CURVES"}:
            continue
        mw = view @ np.array(inst.matrix_world, np.float64)
        if not keep(inst, ob, mw):
            continue
        # 使い回す形は 1 回だけ読む
        key = ob.data.as_pointer() if ob.type == "MESH" else None
        shape = cache.get(key) if key else None
        if shape is None:
            shape = read_shape(ob)
            if key:
                cache[key] = shape
        co, tv, cn, mi, lines = shape
        co = (co @ mw[:3, :3].T + mw[:3, 3]).astype(np.float32)
        strokes += [co[i] for i in lines]
        n = len(mi)
        if n == 0:
            continue
        m3 = mw[:3, :3]
        nm = np.linalg.inv(m3) if abs(np.linalg.det(m3)) > 1e-12 else m3.T
        slots = [material(s.material) for s in ob.material_slots] or [material(None)]
        wn = cn @ nm
        wn /= np.maximum(np.linalg.norm(wn, axis=1, keepdims=True), 1e-12)
        p, wn = co[tv], wn.astype(np.float32)
        if cuts:
            m0 = np.array(inst.matrix_world, np.float64)
            box = np.array(ob.bound_box, np.float64) @ m0[:3, :3].T + m0[:3, 3]
            c = (box.min(axis=0) + box.max(axis=0))[:2] / 2
            for lo, hi, z, uid in cuts:
                if ob.original.session_uid == uid and box[:, 2].min() >= z - 1e-3:
                    p, wn, mi = p[:0], wn[:0], mi[:0]
                elif (c >= lo).all() and (c <= hi).all() and len(mi):
                    # view は向きと位置だけを変えるので、上の向きに測れば、もとの高さになる
                    up = view[:3, 2]
                    q, m = p.reshape(-1, 3, 3), wn.reshape(-1, 3, 3)
                    q, m, i = cut_above(q, m, (q - view[:3, 3]) @ up, z - 1e-3)
                    p, wn, mi = q.astype(np.float32), m.astype(np.float32), mi[i]
            n = len(mi)
            if n == 0:
                continue
        pos.append(p.ravel())
        nor.append(wn.ravel())
        tri_mat.append(np.array(slots, np.uint32)[np.clip(mi, 0, len(slots) - 1)])
        tri_obj.append(np.full(n, no, np.uint32))
    out = [struct.pack("<I", sum(len(m) for m in tri_mat))]
    out += [a.tobytes() for group in (pos, nor, tri_mat, tri_obj) for a in group]
    out.append(struct.pack("<I", len(strokes)))
    for p in strokes:
        out += [struct.pack("<I", len(p)), p.tobytes()]
    return out, mats, sun, lights


def light_from(view, sun):
    """光の来る方（カメラの座標）。サンがなければ、カメラの左上の手前から照らす"""
    return view[:3, :3] @ sun if sun is not None else np.array([-0.55, -0.6, 0.6])


def conditions(hs, size, margin, flags, vm, persp, proj, near, view, sun, lights, mats):
    """描く条件。並びは src/blender.rs の draw と同じ。vm は形の座標からカメラの座標への行列、view はワールドから"""
    light = light_from(view, sun)
    out = struct.pack("<3I2fI", 0x31474E48, *size, hs.paper, margin, flags)
    out += struct.pack("<12f", *vm[:3].ravel())
    out += struct.pack("<I", int(persp))
    out += struct.pack("<6f", proj[0][0], proj[0][2], proj[0][3], proj[1][1], proj[1][2], proj[1][3])
    out += struct.pack("<7f", near, *view[:3, 2], *light)
    kage = {"AUTO": 1 if sun is not None else 0, "ON": 2, "OFF": 0}[hs.kage]
    out += struct.pack("<2I", SKY_NO[hs.sky], kage)
    out += struct.pack("<23f", hs.grain, hs.baren, hs.fiber, hs.zure, hs.mura, hs.maisu, hs.chigai, hs.furubi, hs.line, hs.crease, hs.yokuyo, hs.hoso, hs.iro, hs.boka, hs.sen, hs.kasumi, hs.kasumi_futosa, hs.kasumi_oku, hs.kasumi_katachi, hs.enkin, *view[:3, 0])
    shiro = hs.sakufu == "SHIRO"
    out += struct.pack("<I19f", shiro, hs.haba, hs.kuro, hs.kage_akarusa, hs.kyojaku, hs.arasa, hs.taihi, hs.suji, *view[:3].ravel()) + struct.pack("<I6f", hs.kijun_on, *hs.kijun) + light_bytes(view, lights if shiro else [])
    for i in range(5):
        out += struct.pack("<I2f", INK_NO[getattr(hs, f"ink{i}")], getattr(hs, f"amount{i}"), getattr(hs, f"force{i}"))
    return out + struct.pack("<I", len(mats)) + b"".join(mats)


def camera_projection(cam, depsgraph, width, height):
    r = depsgraph.scene.render
    return cam.calc_matrix_camera(depsgraph, x=width, y=height, scale_x=r.pixel_aspect_x, scale_y=r.pixel_aspect_y)


def render_size(scene):
    k = scene.render.resolution_percentage / 100.0
    return max(1, int(scene.render.resolution_x * k)), max(1, int(scene.render.resolution_y * k))


def export(depsgraph, width, height, path):
    """F12: 場面を 1 つのファイルに書く。形はカメラの座標で、写らない物は省く"""
    cam = depsgraph.scene_eval.camera
    hs = depsgraph.scene.hanga
    if cam is None:
        raise RuntimeError("カメラがありません")
    if cam.data.type == "PANO":
        raise RuntimeError("パノラマのカメラでは描けません")
    view = SWAP @ np.array(cam.matrix_world.normalized().inverted(), np.float64)
    proj = camera_projection(cam, depsgraph, width, height)
    persp = cam.data.type == "PERSP"
    # 枠の外にあっても、影が枠の中に落ちる物は送る
    ray = None
    if hs.kage != "OFF" or hs.sakufu == "SHIRO":
        sun = next((np.array(i.matrix_world, np.float64)[:3, 2] for i in depsgraph.object_instances if i.object.type == "LIGHT" and i.object.data.type == "SUN"), None)
        if sun is not None or hs.kage == "ON":
            ray = light_from(view, sun)
    # 白黒の木版では、枠の外の壁や屋根も光をさえぎる。遠くの木の葉のような、小さな物は省く
    shiro = hs.sakufu == "SHIRO"

    def keep(_i, ob, mw):
        return hs.enkin > 0.0 or shiro and large(ob, mw) or not outside(ob, mw, proj, persp, ray)

    geo, mats, sun, lights = gather(depsgraph, view, {}, keep)
    with open(path, "wb") as f:
        f.write(conditions(hs, (width, height), hs.margin, 1, np.eye(4), persp, proj, cam.data.clip_start, view, sun, lights, [material_bytes(m) for m in mats]))
        f.writelines(geo)


def ready_bin():
    # zip から入れると、実行の許可が落ちることがある
    mode = os.stat(BIN).st_mode
    if not mode & stat.S_IXUSR:
        os.chmod(BIN, mode | stat.S_IXUSR)


def read_shape(ob):
    """評価後の形: 頂点、三角形の頂点の番号、三角形の角の法線、素材の番号、線（頂点の番号の並び）"""
    none = np.empty(0, np.int32)
    try:
        me = ob.to_mesh()
    except RuntimeError:
        me = None
    if me is None:
        return np.empty((0, 3)), none, np.empty((0, 3)), none, []
    co = np.empty(len(me.vertices) * 3, np.float32)
    me.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    me.calc_loop_triangles()
    n = len(me.loop_triangles)
    tv, tl, mi = np.empty(n * 3, np.int32), np.empty(n * 3, np.int32), np.empty(n, np.int32)
    cn, lines = np.empty((0, 3)), []
    if n:
        me.loop_triangles.foreach_get("vertices", tv)
        me.loop_triangles.foreach_get("loops", tl)
        me.loop_triangles.foreach_get("material_index", mi)
        cn = np.empty(len(me.loops) * 3, np.float32)
        me.corner_normals.foreach_get("vector", cn)
        cn = cn.reshape(-1, 3)[tl]
    elif len(me.edges):
        # 太さのないカーブは、そのまま主版の線になる
        lines = polylines(me)
    ob.to_mesh_clear()
    return co, tv, cn, mi, lines


def outside(ob, mw, proj, persp, ray=None):
    """物を囲む箱が、画面の 1 つの辺の外にすっかり出ているか（余白の分のゆとりを見る）。ray があれば、影の通り道も箱に含める"""
    if ob.type != "MESH":
        return False
    c = np.array(ob.bound_box, np.float64) @ mw[:3, :3].T + mw[:3, 3]
    if ray is not None:
        c = np.vstack([c, c - ray / max(np.linalg.norm(ray), 1e-9) * SHADOW])
    x, y, z = c[:, 0], c[:, 1], c[:, 2]
    w = 1.5 * (y if persp else np.ones(len(c)))
    u = proj[0][0] * x - proj[0][2] * y + proj[0][3]
    v = proj[1][1] * z - proj[1][2] * y + proj[1][3]
    if not persp:
        u, v = proj[0][0] * x + proj[0][3], proj[1][1] * z + proj[1][3]
    return bool((y < 0).all() or (u > w).all() or (u < -w).all() or (v > w).all() or (v < -w).all())


def large(ob, mw):
    """カメラからの距離に比べて、大きな物か"""
    c = np.array(ob.bound_box, np.float64) @ mw[:3, :3].T + mw[:3, 3]
    return bool(np.linalg.norm(c.max(axis=0) - c.min(axis=0)) > 0.1 * np.linalg.norm(c.mean(axis=0)))


def polylines(me):
    """辺だけのメッシュを、つながった線に分ける"""
    ev = np.empty(len(me.edges) * 2, np.int32)
    me.edges.foreach_get("vertices", ev)
    near = {}
    for a, b in ev.reshape(-1, 2).tolist():
        near.setdefault(a, []).append(b)
        near.setdefault(b, []).append(a)
    out, used = [], set()
    # 端から、残りは輪として
    for start in sorted(near, key=lambda v: len(near[v]) == 2):
        for first in near[start]:
            if (min(start, first), max(start, first)) in used:
                continue
            line, a, b = [start], start, first
            while True:
                used.add((min(a, b), max(a, b)))
                line.append(b)
                nxt = [c for c in near[b] if (min(b, c), max(b, c)) not in used]
                if len(near[b]) != 2 or not nxt:
                    break
                a, b = b, nxt[0]
            out.append(np.array(line, np.int32))
    return out


# 「このコマの明暗にそろえる」で描いている間だけリストになり、描いた絵の明暗の基準が入る
SOROERU = None
# 「SVG を書き出す」で描いている間だけ、書く先が入る
SVG = None


class HangaRenderEngine(bpy.types.RenderEngine):
    bl_idname = "HANGA"
    bl_label = "Hanga（木版画）"
    bl_use_preview = False
    bl_use_eevee_viewport = True

    def render(self, depsgraph):
        scene = depsgraph.scene
        w, h = render_size(scene)
        with tempfile.TemporaryDirectory(prefix="hanga_") as tmp:
            src, dst = os.path.join(tmp, "scene.hng"), os.path.join(tmp, "out.raw")
            try:
                self.update_stats("", "見る: 場面を書き出しています")
                export(depsgraph, w, h, src)
                ready_bin()
                cmd = [BIN, "render", src, dst]
                if SVG is not None:
                    cmd = [BIN, "svg", src, dst, SVG]
                elif scene.hanga.plates_dir and SOROERU is None:
                    cmd.append(bpy.path.abspath(scene.hanga.plates_dir))
                self.update_stats("", "彫って、摺っています")
                p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL if SOROERU is None else subprocess.PIPE, stderr=subprocess.PIPE)
                while True:
                    try:
                        out, err = p.communicate(timeout=0.1)
                        break
                    except subprocess.TimeoutExpired:
                        if self.test_break():
                            p.kill()
                            p.communicate()
                            return
                if p.returncode != 0:
                    raise RuntimeError(err.decode("utf-8", "replace").strip()[-400:] or f"描画プログラムが止まりました（{p.returncode}）")
                px = np.fromfile(dst, np.float32)
                if SOROERU is not None:
                    SOROERU.extend(l for l in out.decode("utf-8", "replace").splitlines() if l.startswith("kijun "))
            except (RuntimeError, OSError) as e:
                self.report({"ERROR"}, f"Hanga: {e}")
                return
        px = px.reshape(h, w, 4)
        if scene.render.use_border and scene.render.use_crop_to_border:
            self.report({"WARNING"}, "Hanga: 範囲を限った描画は未対応なので、範囲の部分を切り出します")
            r = scene.render
            x0, y0 = int(r.border_min_x * w), int(r.border_min_y * h)
            px = px[y0 : y0 + max(1, int(r.border_max_y * h) - y0), x0 : x0 + max(1, int(r.border_max_x * w) - x0)]
        res = self.begin_result(0, 0, px.shape[1], px.shape[0])
        res.layers[0].passes["Combined"].rect.foreach_set(np.ascontiguousarray(px).ravel())
        self.end_result(res)

    # ---- 3D ビューのプレビュー ----

    def view_update(self, _context, depsgraph):
        self._preview().note(depsgraph.updates)

    def view_draw(self, context, depsgraph):
        p = self._preview()
        try:
            p.request(context, depsgraph)
        except (RuntimeError, OSError) as e:
            p.status = f"エラー: {e}"
        p.upload()
        self.update_stats("Hanga", p.status)
        if p.texture is None:
            return
        gpu.state.blend_set("ALPHA_PREMULT")
        self.bind_display_space_shader(depsgraph.scene)
        x0, y0, w, h = p.rect
        draw_texture_2d(p.texture, (x0, y0), w, h)
        self.unbind_display_space_shader()
        gpu.state.blend_set("NONE")

    def _preview(self):
        p = getattr(self, "_pv", None)
        if p is None or p.closed:
            p = self._pv = Preview()
        return p

    def __del__(self):
        p = getattr(self, "_pv", None)
        if p is not None:
            p.close()


# 最後に視点や場面が変わってから、この秒数は下描きで描く
HOLD = 0.25
# 下描きの長い辺の画素数
DRAFT = 800
# 動いているプレビュー
PREVIEWS = set()


class Preview:
    """描画プログラムを起動したままにして、別のスレッドで描く。形は変わったときだけ送る"""

    def __init__(self):
        self.tmp = tempfile.mkdtemp(prefix="hanga_view_")
        self.cond = threading.Condition()
        self.job = None  # (形のバイト列か None, 条件, 大きさ, 下描きか)
        self.done = None  # (大きさ, 画素)
        self.proc = None
        self.closed = self.moving = False
        self.redraw = 0  # 3D ビューを、あと何回描き直すか
        self.geo_dirty = self.mat_dirty = True
        self.shapes, self.mats, self.colors, self.sun, self.lights = {}, [], [], None, []
        self.local = None
        self.sent = self.last = None
        self.changed = self.lost = 0.0
        self.texture, self.rect, self.status = None, (0, 0, 1, 1), "彫っています"
        self.thread = threading.Thread(target=self.work, daemon=True)
        self.thread.start()
        PREVIEWS.add(self)

    # ---- Blender のスレッド ----

    def note(self, updates):
        for u in updates:
            i = u.id
            if u.is_updated_geometry:
                self.shapes.clear()
            if isinstance(i, (bpy.types.Material, bpy.types.NodeTree, bpy.types.Image)):
                self.mat_dirty = True
            if isinstance(i, bpy.types.Object) and i.type == "CAMERA":
                continue
            if u.is_updated_geometry or u.is_updated_transform or isinstance(i, (bpy.types.Collection, bpy.types.Light)):
                self.geo_dirty = True

    def reset(self):
        """やり直しなどで、中身が入れ替わったかもしれないとき"""
        self.shapes.clear()
        self.geo_dirty = self.mat_dirty = True

    def request(self, context, depsgraph):
        space, rv, region = context.space_data, context.region_data, context.region
        hs = depsgraph.scene.hanga
        # 失敗したら形が届いていないかもしれないので、少し置いてから、次に描き直すときに全部送る
        if self.lost and time.monotonic() - self.lost > 2.0:
            self.lost, self.geo_dirty, self.sent = 0.0, True, None
        if space.local_view != self.local:
            self.local, self.geo_dirty = space.local_view, True
        geo = None
        if self.geo_dirty:

            def keep(inst, ob, _mw):
                o = (inst.parent if inst.is_instance else ob).original
                return o.visible_in_viewport_get(space)

            geo, mats, self.sun, self.lights = gather(depsgraph, np.eye(4), self.shapes, keep)
            # 評価後の素材はすぐ無効になるので、番号で覚える
            self.mats = [m.original.session_uid if m else None for m in mats]
            self.geo_dirty, self.mat_dirty = False, True
        by_uid = {m.session_uid: m for m in bpy.data.materials}
        mats = [by_uid.get(u) for u in self.mats]
        if self.mat_dirty:
            self.colors = [struct.pack("<3f", *base_color(m.evaluated_get(depsgraph))) if m else None for m in mats]
            self.mat_dirty = False
        mats = [c + plate_bytes(m) if m and c else material_bytes(None) for m, c in zip(mats, self.colors)]

        W, H = region.width, region.height
        win = np.array(rv.window_matrix, np.float64)
        view = SWAP @ np.array(rv.view_matrix, np.float64)
        persp = abs(win[3][3] - 1.0) > 1e-6
        rect, margin, flags = (0, 0, W, H), 0.0, 0
        near = space.clip_start if persp else -space.clip_end / 2
        cam = depsgraph.scene_eval.camera
        if rv.view_perspective == "CAMERA" and cam and cam.type == "CAMERA" and cam.data.type != "PANO":
            # カメラの枠の中だけを、F12 と同じ 1 枚の絵として描く
            rw, rh = render_size(depsgraph.scene)
            proj = np.array(camera_projection(cam, depsgraph, rw, rh), np.float64)
            near, margin, flags = cam.data.clip_start, hs.margin, 1
            box = []
            for k, size in ((0, W), (1, H)):
                a = win[k][k] / proj[k][k]
                b = a * proj[k][2] - win[k][2] if persp else win[k][3] - a * proj[k][3]
                box.append(((b - a + 1) / 2 * size, a * size))
            rect = (box[0][0], box[1][0], box[0][1], box[1][1])
            win = proj
        now = time.monotonic()
        # 拡大しても、領域の大きさより細かくは描かない
        k = min(1.0, max(W, H) / max(rect[2], rect[3]))
        size = [max(1, round(v * k)) for v in rect[2:]]

        def make(size, flags):
            return conditions(hs, size, margin, flags, view, persp, win, near, view, self.sun, self.lights, mats)

        full = make(size, flags | 4)
        self.rect = rect
        if geo is not None or full != self.last:
            if self.last is not None:
                self.changed = now
            self.last = full
        self.moving = now - self.changed < HOLD
        if self.moving:
            k = min(1.0, DRAFT / max(size))
            size = [max(1, round(v * k)) for v in size]
            full = make(size, flags | 2)
        if geo is None and full == self.sent:
            return
        self.sent = full
        with self.cond:
            # まだ送っていない形は、次の頼みに引き継ぐ
            if geo is None and self.job is not None:
                geo = self.job[0]
            self.job = (geo, full, size, self.moving)
            self.cond.notify()

    def upload(self):
        with self.cond:
            d, self.done = self.done, None
        if d is not None:
            (w, h), px = d
            self.texture = gpu.types.GPUTexture((w, h), format="RGBA16F", data=gpu.types.Buffer("FLOAT", w * h * 4, px))

    def close(self):
        PREVIEWS.discard(self)
        with self.cond:
            self.closed = True
            self.cond.notify()
            p = self.proc
        if p is not None:
            p.kill()
        self.thread.join(timeout=2.0)
        shutil.rmtree(self.tmp, ignore_errors=True)

    # ---- 別のスレッド（bpy には触らない） ----

    def ask(self, *words):
        self.proc.stdin.write("\t".join(words).encode() + b"\n")
        self.proc.stdin.flush()
        a = self.proc.stdout.readline().decode("utf-8", "replace").rstrip("\n").split("\t")
        if a[0] != "ok":
            raise RuntimeError(a[1] if len(a) > 1 else "描画プログラムが止まりました")

    def work(self):
        name = lambda n: os.path.join(self.tmp, n)
        while True:
            with self.cond:
                while self.job is None and not self.closed:
                    self.cond.wait()
                if self.closed:
                    break
                (geo, cond, size, draft), self.job = self.job, None
            try:
                t = time.monotonic()
                if self.proc is None or self.proc.poll() is not None:
                    ready_bin()
                    p = subprocess.Popen([BIN, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
                    with self.cond:
                        self.proc = p
                        if self.closed:
                            p.kill()
                if geo is not None:
                    with open(name("geo"), "wb") as f:
                        f.writelines(geo)
                    self.ask("geom", name("geo"))
                with open(name("cond"), "wb") as f:
                    f.write(cond)
                self.ask("draw", name("cond"), name("out"))
                px = np.fromfile(name("out"), np.float32)
                with self.cond:
                    self.done = (size, px)
                self.status = f"{'下描き' if draft else '摺り上がり'} {time.monotonic() - t:.2f} 秒"
            except (RuntimeError, OSError, ValueError) as e:
                if self.closed:
                    break
                self.status = f"エラー: {e}"
                self.lost = time.monotonic()
            # 1 回だけでは、開いた直後の絵が画面に出ないことがある
            self.redraw = 2
        if self.proc is not None:
            self.proc.kill()
            self.proc.wait()


def redraw_timer():
    """描けたときと、動きが止まったときに、3D ビューを描き直す"""
    now, hit = time.monotonic(), False
    for p in list(PREVIEWS):
        if p.moving and now - p.changed >= HOLD:
            p.moving, hit = False, True
        if p.redraw > 0:
            p.redraw, hit = p.redraw - 1, True
    if hit:
        redraw_views()
    return 0.03


def redraw_views(_self=None, _context=None):
    wm = bpy.context.window_manager
    for win in wm.windows if wm else ():
        for area in win.screen.areas:
            if area.type == "VIEW_3D":
                area.tag_redraw()


@bpy.app.handlers.persistent
def after_undo(*_):
    for p in list(PREVIEWS):
        p.reset()


def close_previews():
    for p in list(PREVIEWS):
        p.close()



class HANGA_OT_color(bpy.types.Operator):
    bl_idname = "hanga.use_standard"
    bl_label = "絵具の色をそのまま出す"
    bl_description = "カラーマネジメントのビュー変換を Standard にする（AgX などでは紙が灰色にくすむ）"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        v = context.scene.view_settings
        v.view_transform = "Standard"
        v.look = "None"
        v.exposure, v.gamma = 0.0, 1.0
        return {"FINISHED"}


class HANGA_OT_soroeru(bpy.types.Operator):
    bl_idname = "hanga.soroeru"
    bl_label = "このコマの明暗にそろえる"
    bl_description = "アニメのために、今のコマを一度描いて明暗の基準を決め、どのコマでもそれを使う"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        global SOROERU
        h, r = context.scene.hanga, context.scene.render
        old = h.kijun_on, r.use_compositing, r.use_sequencer
        # 3D ビューに見える物とレンダーに写る物は違うので、F12 と同じ道を通して基準を決める。
        # コンポジターのファイル出力と、動画の編集には、触らせない
        h.kijun_on = r.use_compositing = r.use_sequencer = False
        SOROERU = []
        try:
            bpy.ops.render.render(scene=context.scene.name)
            if not SOROERU:
                raise RuntimeError("明暗の基準を決められませんでした")
            h.kijun = [float(x) for x in SOROERU[0].split()[1:]]
        except RuntimeError as e:
            h.kijun_on = old[0]
            self.report({"ERROR"}, str(e))
            return {"CANCELLED"}
        finally:
            SOROERU = None
            r.use_compositing, r.use_sequencer = old[1:]
        h.kijun_on = True
        return {"FINISHED"}

    @classmethod
    def poll(cls, context):
        return context.scene.render.engine == "HANGA" and context.scene.hanga.sakufu == "SHIRO" and context.scene.camera is not None


class HANGA_OT_svg(bpy.types.Operator, ExportHelper):
    bl_idname = "hanga.svg"
    bl_label = "SVG を書き出す"
    bl_description = "今のコマを彫り、版の輪郭を SVG の図形にして書く。錦絵は版ごとのレイヤーに、白黒は黒い板と白い彫り跡に分かれる。木目や紙の目は入らない"

    filename_ext = ".svg"
    filter_glob: StringProperty(default="*.svg", options={"HIDDEN"})

    def execute(self, context):
        global SVG
        r = context.scene.render
        path = os.path.abspath(bpy.path.abspath(self.filepath))
        if os.path.isdir(path) or not os.path.isdir(os.path.dirname(path)):
            self.report({"ERROR"}, f"ここには書けません: {path}")
            return {"CANCELLED"}
        before = os.stat(path).st_mtime_ns if os.path.exists(path) else 0
        # F12 と同じ道を通して描く。コンポジターのファイル出力と、動画の編集には、触らせない
        old = r.use_compositing, r.use_sequencer
        r.use_compositing = r.use_sequencer = False
        SVG = path
        try:
            bpy.ops.render.render(scene=context.scene.name)
        except RuntimeError as e:
            self.report({"ERROR"}, str(e))
            return {"CANCELLED"}
        finally:
            SVG = None
            r.use_compositing, r.use_sequencer = old
        if not os.path.exists(path) or os.stat(path).st_mtime_ns == before:
            self.report({"ERROR"}, "SVG を書き出せませんでした")
            return {"CANCELLED"}
        self.report({"INFO"}, f"SVG を書き出しました: {path}")
        return {"FINISHED"}

    @classmethod
    def poll(cls, context):
        return context.scene.render.engine == "HANGA" and context.scene.camera is not None


class Panel:
    bl_space_type = "PROPERTIES"
    bl_region_type = "WINDOW"
    COMPAT_ENGINES = {"HANGA"}

    @classmethod
    def poll(cls, context):
        return context.engine == "HANGA"


class HANGA_PT_suri(Panel, bpy.types.Panel):
    bl_label = "摺り"
    bl_context = "render"

    def draw(self, context):
        c, h = self.layout, context.scene.hanga
        v = context.scene.view_settings
        if v.view_transform != "Standard" or v.look != "None" or v.exposure != 0.0 or v.gamma != 1.0:
            b = c.box()
            b.label(text="ビュー変換で色が変わります", icon="ERROR")
            b.operator("hanga.use_standard")
        c.use_property_split = True
        c.prop(h, "sakufu")
        if h.sakufu == "SHIRO":
            c.prop(h, "sky")
            col = c.column(align=True)
            col.prop(h, "ink0", text="墨")
            r = col.row(align=True)
            r.use_property_split = False
            r.prop(h, "amount0", slider=True)
            r.prop(h, "force0", slider=True)
            c.prop(h, "mura", slider=True)
            c.prop(h, "maisu")
            c.prop(h, "chigai", slider=True)
            c.prop(h, "furubi", slider=True)
            return
        c.prop(h, "recipe")
        c.prop(h, "sky")
        for i in range(5):
            col = c.column(align=True)
            col.prop(h, f"ink{i}")
            r = col.row(align=True)
            r.use_property_split = False
            r.prop(h, f"amount{i}", slider=True)
            r.prop(h, f"force{i}", slider=True)
        c.prop(h, "mura", slider=True)
        c.prop(h, "maisu")
        c.prop(h, "chigai", slider=True)
        c.prop(h, "furubi", slider=True)


class HANGA_PT_hori(Panel, bpy.types.Panel):
    bl_label = "彫り"
    bl_context = "render"

    def draw(self, context):
        c, h = self.layout, context.scene.hanga
        c.use_property_split = True
        nishikie = ("line", "yokuyo", "hoso", "crease", "iro", "boka", "kage", "sen", "enkin")
        for p in ("haba", "kuro", "kage_akarusa", "taihi", "suji", "kyojaku", "arasa", "line", "hoso", "crease", "enkin") if h.sakufu == "SHIRO" else nishikie:
            c.prop(h, p)
        if h.sakufu == "SHIRO":
            col = c.column(align=True)
            col.operator("hanga.soroeru")
            if any(h.kijun):
                col.prop(h, "kijun_on")
        c.prop(h, "kasumi")
        if h.kasumi:
            for p in ("kasumi_futosa", "kasumi_oku", "kasumi_katachi"):
                c.prop(h, p)
        c.prop(h, "plates_dir")
        c.operator("hanga.svg", icon="EXPORT")


class HANGA_PT_kami(Panel, bpy.types.Panel):
    bl_label = "紙と手ざわり"
    bl_context = "render"

    def draw(self, context):
        c, h = self.layout, context.scene.hanga
        c.use_property_split = True
        for p in ("paper", "margin", "grain", "baren", "fiber", "zure"):
            c.prop(h, p)


class HANGA_PT_material(Panel, bpy.types.Panel):
    bl_label = "版（Hanga）"
    bl_context = "material"

    @classmethod
    def poll(cls, context):
        return context.engine == "HANGA" and context.material

    def draw(self, context):
        c, m, s = self.layout, context.material, context.scene.hanga
        h = m.hanga
        c.use_property_split = True
        n = next((n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None) if m.node_tree else None
        if n and not n.inputs["Base Color"].is_linked:
            c.prop(n.inputs["Base Color"], "default_value", text="色")
        else:
            c.prop(m, "diffuse_color", text="色")
        if s.sakufu == "SHIRO":
            for p in ("shitsukan", "katana", "horisen", "line", "sukeru"):
                c.prop(h, p)
            self.draw_nami(c, h, ("nami_kan", "nami_futosa"))
            return
        c.prop(h, "auto")
        if not h.auto:
            col = c.column(heading="彫る版", align=True)
            for i in range(4):
                ink = next(k[1] for k in INKS if k[0] == getattr(s, f"ink{i + 1}"))
                col.prop(h, "plates", index=i, text=f"{i + 1}: {ink}")
        c.prop(h, "line")
        c.prop(h, "shade")
        c.prop(h, "bokashi")
        c.prop(h, "sukeru")
        c.prop(h, "horisen")
        self.draw_nami(c, h, ("nami_kan", "nami_futosa", "nami_tani", "nami_itadaki"))

    @staticmethod
    def draw_nami(c, h, names):
        c.prop(h, "nami")
        if h.nami:
            for p in names:
                c.prop(h, p)


class HANGA_PT_object(Panel, bpy.types.Panel):
    bl_label = "吹抜屋台（Hanga）"
    bl_context = "object"

    @classmethod
    def poll(cls, context):
        return context.engine == "HANGA" and context.object and context.object.type in {"MESH", "CURVE", "SURFACE", "FONT", "META"}

    def draw(self, context):
        c, h = self.layout, context.object.hanga
        c.use_property_split = True
        c.prop(h, "fukinuki")
        if h.fukinuki:
            c.prop(h, "fukinuki_takasa")


CLASSES = (HangaScene, HangaMaterial, HangaObject, HangaRenderEngine, HANGA_OT_color, HANGA_OT_soroeru, HANGA_OT_svg, HANGA_PT_suri, HANGA_PT_hori, HANGA_PT_kami, HANGA_PT_material, HANGA_PT_object)
# Blender の標準のパネルのうち、このエンジンでも意味のあるもの
SHARED = (
    "RENDER_PT_format", "RENDER_PT_frame_range", "RENDER_PT_output", "RENDER_PT_color_management",
    "MATERIAL_PT_viewport", "EEVEE_MATERIAL_PT_context_material", "DATA_PT_lens", "DATA_PT_camera",
    "DATA_PT_context_light", "DATA_PT_light", "DATA_PT_context_camera",
)  # fmt: skip


def shared_panels():
    for name in SHARED:
        p = getattr(bpy.types, name, None)
        if p is not None and hasattr(p, "COMPAT_ENGINES"):
            yield p


def register():
    # どの設定を変えても、プレビューを描き直す
    for c in (HangaScene, HangaMaterial):
        for p in c.__annotations__.values():
            p.keywords.setdefault("update", redraw_views)
    for c in CLASSES:
        bpy.utils.register_class(c)
    bpy.types.Scene.hanga = PointerProperty(type=HangaScene)
    bpy.types.Object.hanga = PointerProperty(type=HangaObject)
    bpy.types.Material.hanga = PointerProperty(type=HangaMaterial)
    for p in shared_panels():
        p.COMPAT_ENGINES.add("HANGA")
    bpy.app.timers.register(redraw_timer, persistent=True)
    for h in (bpy.app.handlers.undo_post, bpy.app.handlers.redo_post):
        h.append(after_undo)
    atexit.register(close_previews)


def unregister():
    atexit.unregister(close_previews)
    for h in (bpy.app.handlers.undo_post, bpy.app.handlers.redo_post):
        if after_undo in h:
            h.remove(after_undo)
    if bpy.app.timers.is_registered(redraw_timer):
        bpy.app.timers.unregister(redraw_timer)
    close_previews()
    for p in shared_panels():
        p.COMPAT_ENGINES.discard("HANGA")
    del bpy.types.Object.hanga
    del bpy.types.Material.hanga
    del bpy.types.Scene.hanga
    for c in reversed(CLASSES):
        bpy.utils.unregister_class(c)
