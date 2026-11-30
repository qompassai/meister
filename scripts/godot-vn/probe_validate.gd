extends SceneTree
## Layer-2 (engine) validation probe for Dialogic projects.
##
## Copied into a project as res://.meister_validate/probe_validate.gd by
## validate.sh and run with:
##   godot --headless --path PROJECT --script res://.meister_validate/probe_validate.gd -- --files=res://a.dtl,res://b.dch
##
## Runs in game mode (no editor), i.e. under the same conditions the
## exported game sees: Dialogic's resource directories come from
## project settings alone. For every listed file it loads the resource
## through Dialogic's own format loaders, checks the type, and — for
## timelines — forces the event parse and resolves the identifier the
## way Dialogic.start() will. Prints ENGINE OK / ENGINE INVALID lines;
## exit code 0 only if everything passed.

func _init() -> void:
	var files: Array[String] = []
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--files="):
			for f in arg.trim_prefix("--files=").split(","):
				if not f.is_empty():
					files.append(f)
	if files.is_empty():
		print("ENGINE INVALID no --files given")
		quit(2)
		return

	# A bare --script MainLoop does not auto-register GDScript resource
	# format loaders (normal game mode does — the trial title's game
	# run proves it). Register Dialogic's two loaders explicitly so
	# this probe exercises the same load path the game uses.
	ResourceLoader.add_resource_format_loader(DialogicTimelineFormatLoader.new())
	ResourceLoader.add_resource_format_loader(DialogicCharacterFormatLoader.new())

	# NOTE: deliberately no DialogicResourceUtil.update() here. That
	# call re-scans res:// and would rescue a project whose editor
	# never registered its directories — the failure this layer exists
	# to catch. The game gets settings only; so does the probe.
	var failures := 0
	for path in files:
		if path.ends_with(".dch"):
			var res := load(path)
			if res == null or not res is DialogicCharacter:
				print("ENGINE INVALID ", path, ": does not load as DialogicCharacter")
				failures += 1
				continue
			var by_id: Resource = DialogicResourceUtil.get_character_resource(res.get_identifier())
			if by_id == null:
				print("ENGINE INVALID ", path, ": identifier ", res.get_identifier(), " not resolvable from directories")
				failures += 1
				continue
			print("ENGINE OK character ", path, " id=", res.get_identifier(), " name=", res.display_name)
		elif path.ends_with(".dtl"):
			var res := load(path)
			if res == null or not res is DialogicTimeline:
				print("ENGINE INVALID ", path, ": does not load as DialogicTimeline")
				failures += 1
				continue
			if not res.events_processed:
				res.process()
			var events: Array = res.events
			if events.is_empty():
				print("ENGINE INVALID ", path, ": parses to zero events")
				failures += 1
				continue
			var by_id: Resource = DialogicResourceUtil.get_timeline_resource(res.get_identifier())
			if by_id == null:
				print("ENGINE INVALID ", path, ": identifier ", res.get_identifier(), " not resolvable from directories")
				failures += 1
				continue
			print("ENGINE OK timeline ", path, " id=", res.get_identifier(), " events=", events.size())
		else:
			print("ENGINE INVALID ", path, ": unknown extension")
			failures += 1
	if failures > 0:
		print("ENGINE RESULT INVALID failures=", failures)
		quit(1)
		return
	print("ENGINE RESULT OK files=", files.size())
	quit(0)
