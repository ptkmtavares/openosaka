# Mannequin

A wooden doll in Osaka's place: twelve faces, a yarn ponytail that falls and a coat of blue paint in its wardrobe.
[Replacing Osaka](https://ptkmtavares.github.io/openosaka/modding/Replacing-Osaka.html) explains each part.

`mod/` is ready to install:

    openosaka mod add mod

`fit.py` built its model and its images. It needs Python 3.11 and reads the joints of your imported game:

    python3 fit.py /path/to/content/base/models/OSAKA.glb
    openosaka mod update mod
