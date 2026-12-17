The tag-role model's weights go in this folder as tag-roles.safetensors,
with their settings file beside them as tag-roles.json.

Neither file is kept in the repository. app/weights/fetch.sh puts them here
and checks the weights against the checksum in app/weights/MODEL. A build
made without them works and points out no tags.
