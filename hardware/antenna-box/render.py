"""Preview renders of the antenna box.

Run with: blender -b -P render.py   (after antenna_box.py)
"""
import math
import os

import bpy
from mathutils import Vector

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "out")

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def load(name, color):
    bpy.ops.wm.stl_import(filepath=os.path.join(OUT, name + ".stl"))
    obj = bpy.context.selected_objects[0]
    obj.color = (*color, 1)
    bb = [Vector(c) for c in obj.bound_box]
    size = [max(v[i] for v in bb) - min(v[i] for v in bb) for i in range(3)]
    low = min(v.z for v in bb)
    print(f"{name}: {size[0]:.1f} x {size[1]:.1f} x {size[2]:.1f} mm, z from {low:.1f}")
    return obj


objs = {
    "base": load("base", (0.62, 0.64, 0.66)),
    "lid": load("lid", (0.85, 0.86, 0.88)),
    "preview_panel": load("preview_panel", (0.02, 0.05, 0.16)),
    "preview_magnets": load("preview_magnets", (0.03, 0.03, 0.03)),
    "preview_antenna": load("preview_antenna", (0.05, 0.05, 0.05)),
    "preview_inner": load("preview_inner", (0.10, 0.45, 0.20)),
}

cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
cam.data.type = "ORTHO"
cam.data.clip_end = 5000
scene.collection.objects.link(cam)
scene.camera = cam
scene.render.engine = "BLENDER_WORKBENCH"
scene.display.shading.light = "STUDIO"
scene.display.shading.color_type = "OBJECT"
scene.display.shading.show_cavity = True
scene.display.shading.show_object_outline = True
scene.display.shading.background_type = "VIEWPORT"
scene.display.shading.background_color = (0.9, 0.9, 0.9)
scene.view_settings.view_transform = "Standard"
scene.render.resolution_x, scene.render.resolution_y = 1400, 900


def shot(name, direction, target, scale, visible, lift=0):
    for key, obj in objs.items():
        obj.hide_render = key not in visible
        obj.location.z = lift if key in ("lid", "preview_panel", "preview_antenna") else 0
    d = Vector(direction).normalized()
    cam.location = Vector(target) + d * 1000
    cam.rotation_euler = (-d).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = scale
    scene.render.filepath = os.path.join(OUT, name + ".png")
    bpy.ops.render.render(write_still=True)


everything = list(objs)
shot("view_outside", (-1, -0.9, 0.7), (0, 0, 60), 330, everything)
shot("view_side", (0, -1, 0), (0, 0, 90), 320, everything)
shot("view_open", (-0.5, -0.8, 1.0), (0, 0, 55), 300,
     ["base", "lid", "preview_inner"], lift=90)
shot("view_under", (-0.5, -0.6, -1.0), (0, 0, 20), 240, ["base", "preview_magnets"])
shot("view_lid", (0, 0, 1), (0, 0, 40), 190, ["lid"])
shot("view_tether", (1, 0.5, 0.9), (50, 20, 25), 140, ["base"])
shot("view_assembled_no_lid", (-0.5, -0.8, 0.9), (0, 0, 25), 300,
     ["base", "preview_inner", "preview_magnets"])
