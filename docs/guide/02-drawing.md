# 2. Drawing

## The drawing tools

| Tool | Key | How |
| --- | --- | --- |
| Line | L | click, click, click; close a loop and it becomes a face |
| Rectangle | R | two corners. Type `5,4` for an exact size |
| Rotated Rectangle | | one side, then the other |
| Circle | C | center, then radius. Type a number of sides, like `24s` |
| Polygon | N | center, then a corner |
| Ring / Torus | | center, then the ring's radius, then the tube's (below) |
| 2-Point Arc | A | the two ends, then the bulge |
| Arc (center) / 3-Point Arc / Pie | | from the tool bar or Shift+S |
| Freehand | | drag to draw; close it for a face |
| Curve | U | click points; a smooth curve goes through all of them (below) |

### Curves through points

The **Curve** tool (**U**, also on the Draw menu) draws a smooth spline through the points you click. Click the first
point, keep clicking, then **double-click** or press **Enter** to finish. Click back on the first point to close the
curve; if the points are flat, a closed curve makes a face. You see the curve as you go, and what you see is what
you get. Esc drops it.

Type a number and Enter to set how many pieces each stretch between two points is cut into (the default is 12; `24` is
smoother, `4` is rougher). The setting stays for the next curve. The result is a chain of edges that is picked,
offset and followed as one curve, like an arc. One Undo takes it back.

A curve that ends on other lines joins them, and if that closes a flat shape you get a face.

To change a curve, double-click it, or right-click it and choose **Edit curve**. Drag its points, press on the line to
add one, and press Delete to remove the one you picked. **Sharp corner** makes the picked point a corner, and the curve is
straight between two corners. Lines and curves joined with **Weld edges** keep the corners where they meet, so you can
edit one outline that has both.

Agents can draw the same thing with `spline {points, closed?, segments?}`, or draw cubic Bezier curves with
`bezier {points, closed?, segments?}`, where the points are anchor, handle, handle, anchor (then handle, handle,
anchor for each next piece).

Lines that cross a face split it; lines that meet make faces on their own.
That's how you cut a door outline into a wall: draw it on the wall, then
push it in.

### Ready-made shapes

**Draw › Ready-made Shapes** opens the **Shapes** tab of the left panel: box, cylinder, sphere, cone, pyramid, wedge, half
sphere and tube. Click a picture, then click where the shape goes: the ground, or a face, which it then stands on. You see
it under the pointer first. Hold **Shift** to place several; **Esc** stops.

The new shape is selected and its sizes are at the top of the Channel Box: type one and press Enter. A round shape also has
a number of **sides**, so a cylinder with 6 is a hexagon. The sizes stay after you move the shape or turn it any way, and
its paint stays when you change them. Scaling it, or reshaping it by hand, makes it ordinary geometry.

A shape starts at a round size in the model's units (20 mm, 1 in, 1 ft or 1 m), made ten times larger or smaller when that
would be hard to see. Each one is a closed solid in a group of its own, ready for Solid Tools and 3D printing. Agents have
the same thing as `shape {shape, at, width, depth?, height?, wall?, sides?, normal?, turn?}`, and change sizes with
`rebuild`.

### Holes

A **hole** is a solid that cuts. In the Shapes tab choose **Hole** instead of **Solid**, then place a shape: on a face it goes
into it, and on the ground it stands up. It is seen through until you cut with it. The same switch is in the Channel Box for a
shape you have, and any closed group can be made a hole from its right-click menu.

Select the solids and the holes and choose **Group and cut the holes** (Make Group does the same). With only a hole
selected, the solid it goes into is found for you. The solids are joined, the holes are cut out, and you get one part.

**Ungroup** gives the shapes back where the part now stands, each with its own sizes, so you can move a hole and cut again.
That still works after you save the file, or move, turn, scale or copy the part. If you reshape the part by hand after cutting,
Ungroup keeps your reshaped part and the shapes are gone.

Exports, renders and the print check leave out holes that have not cut anything yet.

### Rings (torus)

**Ring / Torus** (Draw menu) makes a closed, solid ring in a group. Click the center, on the ground or on a face (the
ring lies flat on what you click), move out and click to set the ring's radius, then move again and click to set the
tube's thickness. It is smooth-shaded and subdivides cleanly with SubD.

In the **Value** box, `0.6, 0.12` sets the ring radius and the tube radius at once (a single `0.6` sets the ring and then
asks for the tube). `48s` sets the pieces around the ring and `48, 16s` also the pieces around the tube (3 to 256 and 3
to 128). `270°` makes a partial ring, for a handle or an arch, closed with flat end caps so it stays solid. The tube must
be thinner than the ring. The tool's card keeps the three numbers, and they stay for the next ring. Agents use
`torus {center, major, minor, normal?, segments?, tube_segments?, sweep?}`.

## Exact sizes: just type

While a tool is running, type the size and press Enter. It goes in the
**Value** box at the bottom right.

- Lengths in any unit: `2.5`, `250cm`, `8'6"`, `12'`, `90mm`. The model's
  units are under **Document › Units**.
- Rectangles: `width,depth`.
- Copies (after a Move with Option/Ctrl): `x5` makes five more in a row, `/5`
  fills the gap with five.

## Snapping (inference)

SketchCraft shows what the cursor is locked to, with a colored dot and a label:

| Dot | Means |
| --- | --- |
| green | **Endpoint** of an edge |
| green | **Intersection**: where a guide line crosses another guide, an edge or an axis |
| green ring | **Center** of an arc or circle |
| blue | **Midpoint** of an edge |
| yellow square | the **Origin** |
| red | **On Edge** |
| blue diamond | **On Face** |
| a red, green or blue line | along an **axis** |

Hover a point, then move away: a dotted line shows when you're lined up with
it ("From Point"). Hover two points and move to where their lines cross: both
dotted lines show and the cursor lands on the crossing ("From Points"). That
finds the middle of a board or a floor: hover the midpoints of two sides that
meet, then move toward the middle. Press an **arrow key** to lock an axis:
→ red, ← green, ↑ blue. **Shift** holds whatever you're locked to.

## Guides and measuring

- **Tape Measure** (T): measures, and clicking an edge then pulling out leaves
  a guide line. Type a distance for an exact offset.
- **Protractor**: an angled guide.
- Guides snap like geometry: the cursor rides along a guide line, and where two
  guides cross (or a guide crosses an edge or an axis) it locks onto the
  **Intersection** as firmly as an endpoint.
- To remove one guide, click it with **Select** and press **Delete**, or click
  it with the **Eraser**. Edit > Clear guides still removes them all.
- **Dimension** (D): click, click, pull out. **Text** (W): a label with a leader.

Next: [Shaping](03-shaping.md)
