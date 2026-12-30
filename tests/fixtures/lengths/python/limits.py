import os

LONGEST = 40
if os.environ.get("DATABASE") == "mysql":
    DOUBTFUL = 20
else:
    DOUBTFUL = 255
