try:
    from enum import StrEnum
except ImportError:
    from enum import Enum

    class StrEnum(str, Enum):
        pass


class Mood(StrEnum):
    HAPPY = "happy"
    SAD = "sad"


MOODS = ["happy", "sad"]
