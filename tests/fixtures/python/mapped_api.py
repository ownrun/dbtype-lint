from enum import Enum


# The column holds the other one.
class Mood(str, Enum):
    HAPPY = "happy"
    ALL = "all"
