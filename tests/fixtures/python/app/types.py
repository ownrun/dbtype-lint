from sqlalchemy import Enum, String, TypeDecorator

from app.kinds import Mood

SharedMood = Enum(Mood, values_callable=lambda moods: [one.value for one in moods], name="shared_mood")


class MoodText(TypeDecorator):
    impl = String
