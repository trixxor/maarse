"""Parametric car-roof antenna box, first draft.

Run with: FreeCADCmd.exe antenna_box.py
Writes base.stl, lid.stl and antenna_box.step to ./out.

Both parts print without supports, flat side down as modelled. Where a hole
starts above a flat ceiling, two STEP high cuts (a slot, then a square) let
the printer bridge the ceiling in two directions, so the hole stays open.

Axes: x = driving direction (front is -x), y = width, z = up. z=0 is the roof.
All sizes are millimetres. Sizes marked ESTIMATE come from photos: measure them.
"""
import os

import FreeCAD as App
import MeshPart
import Part

V = App.Vector

# Components (assumed sizes: length x, width y, height z)
PANEL = (100.0, 100.0, 3.0)     # thickness is an ESTIMATE
PANEL_BOX = 7.0                 # ESTIMATE: depth of the 5 V box on the panel back
PANEL_BOX_W = 45.0              # that box is about 45 x 45
POCKET = PANEL_BOX_W + 4.0      # 2 mm play on each side
HOLDER = (79.0, 77.0, 21.0)     # 4x 18650 with solder pins, wired in PARALLEL
HOLDER_LIFT = 3.0               # room under the holder for pins and wires
XIAO = (21.0, 18.0, 12.0)       # XIAO nRF52840 + Wio-SX1262
CHARGER = (17.0, 26.0, 5.0)     # TP4056 USB-C board with protection
MAGNET_D, MAGNET_H = 32.0, 8.2  # pot magnet with 5 mm countersunk hole
RUBBER = 0.8                    # disc of bicycle inner tube under each magnet
N_HOLE, N_NUT = 16.2, 23.5      # N bulkhead, 20 mm thread; flange pocket below
N_WALL = 4.0                    # carries the wind load on the antenna
N_DEPTH = 25.0                  # free room below the wall: connector and cable

# Shell
ROOF_GAP = 1.5                  # skirt edge above the roof
FLOOR = 3.2
CAV_X, CAV_Y = 119.0, 95.0
GROOVE_IN = 2.4                 # wall between the cavity and the gasket groove
TOP_X, TOP_Y = 132.0, 109.0
NOSE = 4.0                      # top edge (and panel) moved forward of TOP_X
TOP_FRONT = -TOP_X / 2 - NOSE
TOP_R = 5.0                     # small, or the panel corners thin the lip
LIP = 4.0                       # wall around the panel at the top
SLOPE_FRONT, SLOPE_REAR, SLOPE_SIDE = 12.0, 12.0, 10.0  # short nose, less plastic
POCKET_FLOOR = 1.6
LID = PANEL[2] + PANEL_BOX + POCKET_FLOOR  # flat underside: all pockets inside
WIRE_ROOM = 1.0
STEP = 0.24                     # one print layer for sequential bridging

FLOOR_BOTTOM = RUBBER + MAGNET_H
FLOOR_TOP = FLOOR_BOTTOM + FLOOR
HOLDER_Z = FLOOR_TOP + HOLDER_LIFT
SPLIT = HOLDER_Z + HOLDER[2] + WIRE_ROOM
TOP = SPLIT + LID

BOSSES = [(x, y) for x in (-56.0, 56.0) for y in (-44.0, 44.0)]
BOSS_D = 9.0
# must stay clear of the lid screw counterbores, or the box cannot be opened
MAGNETS = [(x, y) for x in (-38.0, 38.0) for y in (-32.0, 32.0)]

HOLDER_X0 = -CAV_X / 2
XIAO_POS = (22.5, 6.0)          # front-left corner
CHARGER_POS = (22.0, -24.0)
N_POS = (49.5, 0.0)


def rounded(x0, x1, y0, y1, r, z):
    """Rounded rectangle wire in the plane z."""
    k = r * (1 - 0.7071067811865476)
    p = lambda x, y: V(x, y, z)
    line = lambda a, b: Part.LineSegment(a, b).toShape()
    arc = lambda a, m, b: Part.Arc(a, m, b).toShape()
    return Part.Wire([
        line(p(x0 + r, y0), p(x1 - r, y0)),
        arc(p(x1 - r, y0), p(x1 - k, y0 + k), p(x1, y0 + r)),
        line(p(x1, y0 + r), p(x1, y1 - r)),
        arc(p(x1, y1 - r), p(x1 - k, y1 - k), p(x1 - r, y1)),
        line(p(x1 - r, y1), p(x0 + r, y1)),
        arc(p(x0 + r, y1), p(x0 + k, y1 - k), p(x0, y1 - r)),
        line(p(x0, y1 - r), p(x0, y0 + r)),
        arc(p(x0, y0 + r), p(x0 + k, y0 + k), p(x0 + r, y0)),
    ])


def prism(x0, x1, y0, y1, r, z0, z1):
    return Part.Face(rounded(x0, x1, y0, y1, r, z0)).extrude(V(0, 0, z1 - z0))


def box(x0, y0, z0, dx, dy, dz):
    return Part.makeBox(dx, dy, dz, V(x0, y0, z0))


def cyl(x, y, z0, z1, d):
    return Part.makeCylinder(d / 2, z1 - z0, V(x, y, z0))


def open_hole(shape, x, y, z, pocket, hole, top):
    """Hole of diameter `hole` above a pocket of diameter `pocket` ending at z."""
    slot = box(x - pocket / 2, y - hole / 2, z, pocket, hole, STEP)
    shape = shape.cut(slot.common(cyl(x, y, z, z + STEP, pocket)))
    shape = shape.cut(box(x - hole / 2, y - hole / 2, z + STEP, hole, hole, STEP))
    return shape.cut(cyl(x, y, z + STEP, top, hole))


# Outer body: sloped loft, cut at the split plane
bottom = rounded(TOP_FRONT - SLOPE_FRONT, TOP_X / 2 + SLOPE_REAR,
                 -TOP_Y / 2 - SLOPE_SIDE, TOP_Y / 2 + SLOPE_SIDE, 22.0, ROOF_GAP)
top = rounded(TOP_FRONT, TOP_X / 2, -TOP_Y / 2, TOP_Y / 2, TOP_R, TOP)
outer = Part.makeLoft([bottom, top], True, True)

big = 400.0
base = outer.common(box(-big / 2, -big / 2, 0, big, big, SPLIT))
lid = outer.common(box(-big / 2, -big / 2, SPLIT, big, big, LID))

# ---- base ----
# One round pocket per magnet; the flat bottom around them lies on the print bed
for x, y in MAGNETS:
    base = base.cut(cyl(x, y, ROOF_GAP, FLOOR_BOTTOM, MAGNET_D + 1.0))
base = base.cut(prism(-CAV_X / 2, CAV_X / 2, -CAV_Y / 2, CAV_Y / 2, 6.0, FLOOR_TOP, SPLIT))

# O-ring cord groove (2.5 mm cord)
groove = lambda o, r: prism(-CAV_X / 2 - o, CAV_X / 2 + o, -CAV_Y / 2 - o, CAV_Y / 2 + o,
                            r, SPLIT - 1.8, SPLIT)
base = base.cut(groove(GROOVE_IN + 2.4, 9.0).cut(groove(GROOVE_IN, 7.0)))

# Screw bosses: M3 from below into inserts in the lid. Each tower is joined to
# both walls of its corner over its full height.
inside = prism(-CAV_X / 2, CAV_X / 2, -CAV_Y / 2, CAV_Y / 2, 6.0, FLOOR_TOP - 0.1, SPLIT)
for x, y in BOSSES:
    wall_x = CAV_X / 2 if x > 0 else -CAV_X / 2
    wall_y = CAV_Y / 2 if y > 0 else -CAV_Y / 2
    low_x, low_y = min(x, wall_x), min(y, wall_y)
    len_x, len_y = abs(wall_x - x), abs(wall_y - y)
    z, h = FLOOR_TOP - 0.1, SPLIT - FLOOR_TOP + 0.1
    tower = cyl(x, y, z, SPLIT, BOSS_D).fuse([
        box(low_x, y - BOSS_D / 2, z, len_x, BOSS_D, h),      # to the end wall
        box(x - BOSS_D / 2, low_y, z, BOSS_D, len_y, h),      # to the side wall
        box(low_x, low_y, z, len_x, len_y, h),                # the corner itself
    ])
    base = base.fuse(tower.common(inside))
for x, y in BOSSES:
    seat = SPLIT - 4.0
    base = base.cut(cyl(x, y, ROOF_GAP, seat, 7.0))
    base = open_hole(base, x, y, seat, 7.0, 3.4, SPLIT)


def cradle(x, y, dx, dy, h, gap=0.4, wall=1.6):
    """Low rim around a component, open in the middle of each side for wires."""
    rim = box(x - gap - wall, y - gap - wall, FLOOR_TOP,
              dx + 2 * (gap + wall), dy + 2 * (gap + wall), h)
    rim = rim.cut(box(x - gap, y - gap, FLOOR_TOP, dx + 2 * gap, dy + 2 * gap, h))
    rim = rim.cut(box(x + dx * 0.25, y - 5, FLOOR_TOP, dx * 0.5, dy + 10, h))
    rim = rim.cut(box(x - 5, y + dy * 0.25, FLOOR_TOP, dx + 10, dy * 0.5, h))
    return rim


cavity = box(-CAV_X / 2, -CAV_Y / 2, FLOOR_TOP, CAV_X, CAV_Y, SPLIT - FLOOR_TOP)
for rim in (cradle(HOLDER_X0 + 0.4, -HOLDER[1] / 2, HOLDER[0], HOLDER[1], HOLDER_LIFT + 5.0),
            cradle(*XIAO_POS, XIAO[0], XIAO[1], 3.0),
            cradle(*CHARGER_POS, CHARGER[0], CHARGER[1], 3.0)):
    base = base.fuse(rim.common(cavity))

# Rails that lift the holder; the cell ends with their pins stay free
for y in (-16.0, 16.0):
    base = base.fuse(box(HOLDER_X0 + 0.4, y - 2, FLOOR_TOP, HOLDER[0], 4, HOLDER_LIFT))

# Magnet screws: M5 countersunk from the magnet face, thin nut inside
for x, y in MAGNETS:
    base = open_hole(base, x, y, FLOOR_BOTTOM, MAGNET_D + 1.0, 5.3,
                     FLOOR_TOP + HOLDER_LIFT)

# Finger grip under the rear edge, 45 degree ceiling, to tilt the box off
rear = TOP_X / 2 + SLOPE_REAR
points = [V(rear - 8, -15, 0), V(rear + 3, -15, 0), V(rear + 3, -15, ROOF_GAP + 11),
          V(rear - 8, -15, ROOF_GAP)]
base = base.cut(Part.Face(Part.makePolygon(points + points[:1])).extrude(V(0, 30, 0)))

# Pressure vent: 3 mm hole in the floor, recessed in the underside so it faces
# the roof. An adhesive ePTFE vent sticker (about 10 mm) is stuck on the flat
# floor top over the hole, under the holder (3 mm clearance, y between the rails).
VENT_HOLE, VENT_RECESS = 3.0, 8.0
VENT_X = HOLDER_X0 + 0.4 + HOLDER[0] / 2   # middle under the battery holder
base = base.cut(cyl(VENT_X, 0.0, ROOF_GAP, FLOOR_BOTTOM, VENT_RECESS))
base = open_hole(base, VENT_X, 0.0, FLOOR_BOTTOM, VENT_RECESS, VENT_HOLE, FLOOR_TOP + 1)
# Safety tether: down one hole, along a groove in the underside, up the other.
# No knot under the box, and the cord never touches the roof.
TETHER_X, TETHER_Y, CORD_D = TOP_X / 2 + 5.5, (20.0, 32.0), 5.0
groove_top = ROOF_GAP + CORD_D
for y in TETHER_Y:
    base = base.cut(cyl(TETHER_X, y, ROOF_GAP, TOP, CORD_D))
base = base.cut(box(TETHER_X - CORD_D / 2, TETHER_Y[0], ROOF_GAP,
                    CORD_D, TETHER_Y[1] - TETHER_Y[0], CORD_D))

# ---- lid ----
# Flat underside; heat-set inserts for the screws
for x, y in BOSSES:
    lid = lid.cut(cyl(x, y, SPLIT, SPLIT + 5.0, 4.0))

# Panel recess with three support ribs (air gap, drains out the rear)
PX0 = TOP_FRONT + LIP
lid = lid.cut(box(PX0, -PANEL[1] / 2 - 0.5, TOP - 4.0, PANEL[0] + 1, PANEL[1] + 1, 4.0))
for y in (-35.0, 0.0, 35.0):
    lid = lid.fuse(box(PX0 + 4, y - 2, TOP - 4.0, PANEL[0] - 8, 4, 1.0))
for y in (-20.0, 20.0):
    lid = lid.cut(box(PX0 + PANEL[0] + 0.5, y - 3, TOP - 4.0, TOP_X, 6, 4.0))
# Closed pocket for the box on the back of the panel, so the lid stays tight
BOX_X, BOX_Z = PX0 + 0.5 + PANEL[0] / 2, TOP - PANEL[2] - PANEL_BOX
half = POCKET / 2
# The cable leaves the middle of the box's rear edge, towards the antenna:
# a short channel behind the pocket gives it room to bend down.
CHANNEL_L, CHANNEL_W = 10.0, 8.0
lid = lid.cut(box(BOX_X - half, -half, BOX_Z, POCKET, POCKET, TOP - BOX_Z))
lid = lid.cut(box(BOX_X + half - 0.1, -CHANNEL_W / 2, BOX_Z,
                  CHANNEL_L + 0.1, CHANNEL_W, TOP - BOX_Z))
# Panel wire through the channel floor (seal with silicone)
lid = lid.cut(cyl(BOX_X + half + CHANNEL_L / 2, 0.0, SPLIT, BOX_Z, 5.0))
# N bulkhead for the antenna
lid = lid.cut(cyl(*N_POS, SPLIT, TOP - N_WALL, N_NUT))
lid = open_hole(lid, *N_POS, TOP - N_WALL, N_NUT, N_HOLE, TOP)

# ---- printed gasket (flexible filament), an alternative to the O-ring cord ----
def ring(o_in, o_out, z0, z1):
    """Ring in the cord groove; offsets are measured from its inner edge."""
    def edge(o):
        x, y = CAV_X / 2 + GROOVE_IN + o, CAV_Y / 2 + GROOVE_IN + o
        return prism(-x, x, -y, y, 7.0 + o * 2 / 2.4, z0, z1)

    return edge(o_out).cut(edge(o_in))


# body fills the groove depth, a narrow ridge on top is what gets squeezed
gasket = ring(0.1, 2.3, SPLIT - 1.8, SPLIT).fuse(
    ring(0.75, 1.65, SPLIT, SPLIT + 0.6)).removeSplitter()

base = base.removeSplitter()
lid = lid.removeSplitter()

# ---- checks ----
for mx, my in MAGNETS:
    for bx, by in BOSSES:
        free = ((mx - bx) ** 2 + (my - by) ** 2) ** 0.5 - MAGNET_D / 2 - 3.5
        assert free > 0, f"magnet at {mx},{my} covers the lid screw at {bx},{by}"
# thinnest wall at the front corners of the panel recess
corner = (PX0 - (TOP_FRONT + TOP_R), TOP_Y / 2 - TOP_R - (PANEL[1] / 2 + 0.5))
thin = TOP_R - (min(corner[0], 0) ** 2 + min(corner[1], 0) ** 2) ** 0.5
side = TOP_Y / 2 - PANEL[1] / 2 - 0.5
print(f"panel lip: front {LIP:.1f}, sides {side:.1f}, front corners {thin:.1f} mm")
assert min(LIP, side, thin) >= 2.0, "panel lip too thin"
# the flange pocket needs material towards the panel and must stay off the gasket
to_panel = N_POS[0] - N_NUT / 2 - (PX0 + PANEL[0] + 1)
to_gasket = CAV_X / 2 + GROOVE_IN + 0.1 - (N_POS[0] + N_NUT / 2)
print(f"flange pocket: {to_panel:.2f} mm to the panel recess, {to_gasket:.2f} mm to the gasket")
assert to_panel >= 2.0, "wall between flange pocket and panel recess too thin"
assert to_gasket >= 0.5, "flange pocket reaches the gasket"
# every hole must be open right through
holes = [(base, x, y, 3.4) for x, y in BOSSES]
holes += [(base, x, y, 5.3) for x, y in MAGNETS]
holes += [(base, VENT_X, 0.0, VENT_HOLE), (lid, *N_POS, N_HOLE)]
holes += [(base, TETHER_X, y, CORD_D) for y in TETHER_Y]
for shape, x, y, d in holes:
    left = shape.common(cyl(x, y, 0, TOP, d - 0.1)).Volume
    assert left < 0.01, f"hole at {x},{y} is blocked: {left:.1f} mm3"
print(f"{len(holes)} holes open")
parts = {
    "holder": box(HOLDER_X0 + 0.4, -HOLDER[1] / 2, HOLDER_Z, *HOLDER),
    "xiao": box(*XIAO_POS, FLOOR_TOP, *XIAO),
    "charger": box(*CHARGER_POS, FLOOR_TOP, *CHARGER),
    "panel": box(PX0 + 0.5, -PANEL[1] / 2, TOP - PANEL[2], *PANEL),
    "panel_box": box(PX0 + 0.5 + (PANEL[0] - PANEL_BOX_W) / 2, -PANEL_BOX_W / 2,
                     TOP - PANEL[2] - PANEL_BOX, PANEL_BOX_W, PANEL_BOX_W, PANEL_BOX),
    "n_connector": cyl(*N_POS, TOP - N_WALL - N_DEPTH, TOP - N_WALL, 16.0),
    "magnet_nuts": Part.makeCompound(
        [cyl(x, y, FLOOR_TOP, FLOOR_TOP + 2.7, 9.2) for x, y in MAGNETS]),
}
names = list(parts)
for i, one in enumerate(names):
    for two in names[i + 1:]:
        both = parts[one].common(parts[two]).Volume
        if both > 0.01:
            print(f"clash {one}/{two}: {both:.1f} mm3")
for name, part in parts.items():
    for shell_name, shell in (("base", base), ("lid", lid)):
        clash = part.common(shell).Volume
        print(f"clash {name}/{shell_name}: {clash:.1f} mm3")
for name, shape in (("base", base), ("lid", lid)):
    bb = shape.BoundBox
    print(f"{name}: valid={shape.isValid()} solids={len(shape.Solids)} "
          f"size={bb.XLength:.1f}x{bb.YLength:.1f}x{bb.ZLength:.1f}")
print(f"total height above roof: {TOP:.1f} mm")
print(f"room under the N wall down to the floor: {TOP - N_WALL - FLOOR_TOP:.1f} mm")

# ---- export ----
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "out")
os.makedirs(out, exist_ok=True)


def overhangs(mesh, name):
    """Report faces steeper than 45 degrees that are not on the print bed."""
    bed = mesh.BoundBox.ZMin
    levels = {}
    for f in mesh.Facets:
        z = sum(p[2] for p in f.Points) / 3
        if f.Normal.z < -0.72 and z > bed + 0.1:
            levels[round(z, 1)] = levels.get(round(z, 1), 0.0) + f.Area
    for z, area in sorted(levels.items()):
        print(f"  {name} overhang at {z - bed:.1f} mm above bed: {area:.0f} mm2")


def stl(shape, name):
    mesh = MeshPart.meshFromShape(Shape=shape, LinearDeflection=0.05, AngularDeflection=0.2)
    print(f"{name}.stl watertight={mesh.isSolid()}")
    mesh.write(os.path.join(out, name + ".stl"))
    if name in ("base", "lid"):
        overhangs(mesh, name)


stl(base, "base")
stl(lid, "lid")
clash = gasket.common(base).Volume
print(f"gasket/base: {clash:.1f} mm3, valid={gasket.isValid()}")
flat = gasket.copy()
flat.translate(V(0, 0, 1.8 - SPLIT))
stl(flat, "gasket")
# Preview-only models of the bought parts (not for printing)
stl(Part.makeCompound([parts["panel"], parts["panel_box"]]), "preview_panel")
magnets = Part.makeCompound([cyl(x, y, 0, RUBBER + MAGNET_H, MAGNET_D) for x, y in MAGNETS])
stl(magnets, "preview_magnets")
antenna = Part.makeCompound([cyl(*N_POS, TOP, TOP + 35, 21.0),
                             cyl(*N_POS, TOP + 35, TOP + 200, 12.0)])
stl(antenna, "preview_antenna")
inner = Part.makeCompound([parts["holder"], parts["xiao"], parts["charger"]])
stl(inner, "preview_inner")
Part.makeCompound([base, lid]).exportStep(os.path.join(out, "antenna_box.step"))
