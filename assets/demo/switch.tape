# Records the CudaMgr demo from a real session: two project repositories pinned
# to different toolkits, and nvcc reporting a different version in each.
#
#   vhs assets/demo/switch.tape
#
# Needs: cudamgr on PATH, CUDA 11.8 and 12.6 installed, and the two repositories
# under ~/src with .cuda-version files. See the README in this directory.

Output "assets/demo/switch.mp4"

Set Shell bash
Set FontSize 20
Set Width 1280
Set Height 720
Set Padding 24
Set Margin 24
Set MarginFill "#0b1220"
Set BorderRadius 10
Set TypingSpeed 55ms
Set Theme {"name": "cudamgr", "black": "#0b1220", "red": "#f85149", "green": "#76b900", "yellow": "#e3b341", "blue": "#58a6ff", "purple": "#bc8cff", "cyan": "#39c5cf", "white": "#e6edf3", "brightBlack": "#6e7681", "brightRed": "#ff7b72", "brightGreen": "#7ee787", "brightYellow": "#ffd33d", "brightBlue": "#79c0ff", "brightPurple": "#d2a8ff", "brightCyan": "#56d4dd", "brightWhite": "#ffffff", "background": "#0b1220", "foreground": "#e6edf3", "cursor": "#76b900", "selection": "#264f78"}

Sleep 500ms

Type "cudamgr list"
Enter
Sleep 2s

Type 'eval "$(cudamgr init)"'
Enter
Sleep 1s

Type "cd ~/src/legacy-vision"
Enter
Sleep 1s
Type "nvcc --version | tail -1"
Enter
Sleep 2200ms

Type "cd ~/src/llm-finetune"
Enter
Sleep 1s
Type "nvcc --version | tail -1"
Enter
Sleep 2200ms

Type "cudamgr current"
Enter
Sleep 3s
