extends Node
## Night Ferry — the Dialogic-on-Godot pipeline trial title.
## Starts the intro timeline; presentation is Dialogic's default VN
## layout, added by Dialogic.start(). All story content lives in
## timelines/ (*.dtl) and characters/ (*.dch): canon is the text,
## never the editor.

func _ready() -> void:
	Dialogic.start("intro")
