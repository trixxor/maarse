# Car-roof antenna box (first draft)

Low box for a XIAO nRF52840 with LoRa radio, four 18650 cells, a 100 x 100 mm
solar panel and an external antenna, held on a steel car roof by magnets.

**Status:** modelled only. Not printed, not fitted, not road tested.
All component sizes are assumptions. Measure your parts and edit the
constants at the top of `antenna_box.py` before printing.

## Build

    "C:\Program Files\FreeCAD 1.1\bin\FreeCADCmd.exe" antenna_box.py
    "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" -b -P render.py

Output in `out/`: `base.stl`, `lid.stl`, `antenna_box.step`, preview images.
The `preview_*.stl` files show bought parts and are not for printing.

## Parts

- 4-slot 18650 holder with solder pins, 79 x 77 x 21 mm. Wire all + together
  and all - together (**parallel, 1S4P**). In series it destroys the XIAO.
- TP4056 USB-C board with protection. Panel 5 V to IN+ / IN-, cells to
  B+ / B-, XIAO battery pads to OUT+ / OUT-. It does not stop charging below
  0 degrees C.
- Solar panel 100 x 100 mm with its 5 V box on the back (cable cut and soldered).
- 4 x pot magnets, 32 mm, 8.2 mm high, 5 mm countersunk hole (rated 32 kg each).
- 4 x discs, 32 mm, cut from one layer of bicycle inner tube (about 0.8 mm), glued to the magnet faces.
- 4 x M5 x 16 countersunk screws and 4 x thin M5 nuts (2.7 mm), with silicone
  or sealing washers. Cut off any thread that reaches the holder.
- 4 x M3 x 8 screws with sealing washers, 4 x M3 heat-set inserts (lid).
- Gasket: print `out/gasket.stl` in flexible filament (NinjaFlex/TPU, ridge up,
  100 % infill, slow), or use 50 cm of soft 2.5 mm O-ring cord.
- Adhesive ePTFE vent sticker (about 10 mm, a few kr). Stick it on the floor over the
  3 mm vent hole inside the box. Add a small silica gel bag.
- IPEX to N female bulkhead pigtail (RG178, 20 cm), antenna about 50 g.
  20 mm thread; a large stainless washer under the nut on top. Print the area
  around the connector with 100 % infill.
- Safety cord (3-4 mm polyester or Dyneema), silicone.
  Thread it down one rear hole and up the other, and tie it to a roof rail or
  another fixed point. Keep it short, so the box cannot reach a window.

Still estimates, measure before printing: panel thickness, depth of the box on
the panel, nut size of the N connector.

## Print

ASA (PETG as second choice, never PLA), light colour, 4 walls, 20-30 % infill.
**No supports.** Base and lid both print with the flat underside on the bed.
The flat ceilings (magnet pockets, screw seats, vent, N nut) are bridged in
two 0.24 mm steps, so the holes come out open. Use 0.2 or 0.24 mm layers.

## Assembly

1. Screw the magnets to the base, nuts inside. Stick the rubber discs on.
2. Melt the inserts into the lid bosses.
3. Solder and fit holder, radio, charger, vent and cord.
4. Turn the panel so its cable points at the antenna. Run the wire through
   the hole in the channel behind the pocket, seal it, glue the panel on the
   ribs. Mount the N connector.
5. Close with the M3 screws from below.

There is no outside USB opening: open the lid to use a cable.
Check the hold with a luggage scale before driving with it.
