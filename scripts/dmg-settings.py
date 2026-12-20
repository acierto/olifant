# dmgbuild settings: the standard drag-to-Applications installer window.
# Variables `app` and `background` are passed with dmgbuild -D.
import os
app_path = defines["app"]  # noqa: F821
application = os.path.basename(app_path)
files = [app_path]
symlinks = {"Applications": "/Applications"}
background = defines["background"]  # noqa: F821
format = "UDZO"
window_rect = ((200, 120), (660, 400))
icon_size = 112
text_size = 13
icon_locations = {application: (170, 215), "Applications": (490, 215)}
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
