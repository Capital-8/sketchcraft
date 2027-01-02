# SketchCraft: build a tidy .blend from a model (#1067). Run by SketchCraft, not by hand:
#
#     blender -b --factory-startup --python blend.py -- job.json
#
# job.json: {"glb": the model as SketchCraft's tree .glb, "blend": where to save}
#
# The .glb already has the model's own layout: a node per group (nested, holding the group's own faces), a node per
# placed component with its placement as the node's transform, and one mesh per component shared by its copies. Here:
# - the importer makes those objects; the shared meshes stay shared (linked duplicates)
# - a node's tag (extras.sketchcraft_tag) becomes the collection it is in
# - mesh data takes the component's name, a group node with no faces is a plain axes empty
# - metres, scale 1, textures packed into the .blend so the file stands alone
import json
import sys

import bpy


def say(*parts):
    print("SKETCHCRAFT:", *parts, flush=True)


args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
if not args:
    raise SystemExit("usage: blender -b --python blend.py -- job.json")
with open(args[0], encoding="utf-8") as f:
    job = json.load(f)

say("importing the model")
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.unit_settings.system = "METRIC"
scene.unit_settings.scale_length = 1.0
bpy.ops.import_scene.gltf(filepath=job["glb"])
# glTF is Y-up; the importer turns it back to Blender's Z-up (SketchCraft's own axes), into the data, so no object
# carries a leftover rotation.

say("sorting by tag")
root = scene.collection
tags = {}
for ob in list(scene.objects):
    tag = ob.get("sketchcraft_tag")
    if tag is not None:
        del ob["sketchcraft_tag"]
    if not tag:
        continue
    tag = str(tag)
    col = tags.get(tag)
    if col is None:
        col = bpy.data.collections.new(tag)
        root.children.link(col)
        tags[tag] = col
    for c in list(ob.users_collection):
        c.objects.unlink(ob)
    col.objects.link(ob)

for ob in scene.objects:
    if ob.type == "EMPTY":
        ob.empty_display_type = "PLAIN_AXES"

shared = sum(1 for me in bpy.data.meshes if me.users > 1)
say("objects", len(scene.objects), "meshes", len(bpy.data.meshes), "shared", shared, "collections", len(tags))

try:
    bpy.ops.file.pack_all()
except Exception as e:  # nothing to pack, or a picture that can't be read: the model is still saved
    say("textures not packed:", e)
bpy.ops.wm.save_as_mainfile(filepath=job["blend"], compress=True)
say("saved", job["blend"])
