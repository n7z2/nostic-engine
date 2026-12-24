// Classes only for tests/classes.rs, not the Apartment's: sound.play_from,
// set_volume, is_playing, time, set_group_volume and group_volume from C++.
// SoundProbe, as it begins, plays the Apartment's calm music from 2 s into it
// ("Played"), silences it over half a second, and sets the "Music" group to half
// ("GroupSet" if group_volume says so). At its 30th tick it tags itself "Playing"
// if the voice still plays, "FromTwo" if it's past 2.2 s into its file, then fades
// it out; at its 60th "Ended" once it's gone.
#include <nos/actor.hpp>

class SoundProbe : public nos::Actor {
public:
    void on_begin() override {
        nos::SoundSource music;
        music.sound = "Sounds/Music/apartment_calm.wav";
        music.attenuation.reset();
        voice = sound.play_from(music, nos::SoundPlace::everywhere(), 2.0f);
        if (voice) tags.add(self, "Played");
        sound.set_volume(voice, 0.0f, 0.5f);
        sound.set_group_volume("Music", 0.5f);
        if (sound.group_volume("Music") == 0.5f && sound.group_volume("Voice") == 1.0f) tags.add(self, "GroupSet");
    }

    void on_tick(float) override {
        count += 1;
        if (count == 30) {
            if (sound.is_playing(voice)) tags.add(self, "Playing");
            if (sound.time(voice) > 2.2f) tags.add(self, "FromTwo");
            sound.fade_out(voice, 0.1f);
        } else if (count == 60 && !sound.is_playing(voice) && sound.time(voice) == 0.0f) {
            tags.add(self, "Ended");
        }
    }

private:
    nos::Entity voice;
    int count = 0;
};

extern "C" const NosClass* const* sound_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(SoundProbe)};
    *count = 1;
    return list;
}
