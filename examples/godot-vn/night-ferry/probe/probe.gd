extends Node
## TrialProbe — verification autoload for the Night Ferry trial title.
##
## Inert in normal play. When the game is launched with the user arg
## `--trial-probe`, it plays the game by itself: it advances text,
## picks the choice given by `--probe-choice=N` (default 0), logs every
## handled event with a `PROBE` prefix, optionally saves one viewport
## screenshot (`--probe-shot=<path>`), and quits with exit code 0 when
## the timeline ends or 3 on a 45-second timeout. This is the
## log-verified launch the pipeline's gate runs against the export.

var _active := false
var _choice_index := 0
var _shot_path := ""
var _events := 0
var _choices := 0
var _texts: Array[String] = []
var _elapsed := 0.0
var _tick := 0.0
var _shot_pending := false
var _choice_for_idx := -1
var _choice_attempts := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg == "--trial-probe":
			_active = true
		elif arg.begins_with("--probe-choice="):
			_choice_index = int(arg.trim_prefix("--probe-choice="))
		elif arg.begins_with("--probe-shot="):
			_shot_path = arg.trim_prefix("--probe-shot=")
	if not _active:
		set_process(false)
		return
	Dialogic.event_handled.connect(_on_event_handled)
	Dialogic.timeline_ended.connect(_on_timeline_ended)
	print("PROBE ARMED choice=", _choice_index)


func _process(delta: float) -> void:
	if not _active:
		return
	_elapsed += delta
	if _elapsed > 45.0:
		print("PROBE RESULT TIMEOUT events=", _events, " choices=", _choices)
		get_tree().quit(3)
		return
	_tick += delta
	if _tick < 0.3:
		return
	_tick = 0.0
	if Dialogic.current_state == Dialogic.States.AWAITING_CHOICE:
		# select_choice() works through the layout's choice buttons;
		# attempt a given question a few times, then warn once —
		# headless dummy rendering never shows the buttons, so run
		# the proof under a real (virtual) display.
		if Dialogic.current_event_idx != _choice_for_idx:
			_choice_for_idx = Dialogic.current_event_idx
			_choice_attempts = 0
		var indexes := Dialogic.Choices.get_current_choice_indexes()
		if not indexes.is_empty() and _choice_attempts < 5:
			_choice_attempts += 1
			# Dialogic's button indexes are 1-based (button_idx starts
			# at 1 in get_current_question_info); the probe's
			# --probe-choice is 0-based, hence the +1.
			Dialogic.Choices.select_choice(mini(_choice_index, indexes.size() - 1) + 1)
			_choices += 1
			print("PROBE CHOICE index=", _choice_index, " attempt=", _choice_attempts)
		elif _choice_attempts == 5:
			_choice_attempts += 1
			print("PROBE WARN choice not selectable (no visible choice button?)")
	else:
		Dialogic.Text.skip_text_reveal()
		Dialogic.Inputs.handle_input()


func _on_event_handled(event: Resource) -> void:
	_events += 1
	var line := "PROBE EVENT %d %s" % [_events, event.event_name]
	if event.event_name == "Text":
		var text: String = event.get("text")
		_texts.append(text)
		line += " | " + text.left(60)
	print(line)
	if not _shot_path.is_empty() and not _shot_pending and _texts.size() >= 3:
		_shot_pending = true
		_take_shot.call_deferred()


func _take_shot() -> void:
	await get_tree().create_timer(0.8).timeout
	await RenderingServer.frame_post_draw
	var img := get_viewport().get_texture().get_image()
	var err := img.save_png(_shot_path)
	print("PROBE SHOT path=", _shot_path, " err=", err)


func _on_timeline_ended() -> void:
	print("PROBE RESULT ENDED events=", _events, " choices=", _choices)
	for text in _texts:
		print("PROBE TEXT | ", text)
	get_tree().quit(0)
