// The Apartment's classes. Each one listed here shows up in the editor, under
// Details > Actor class; a kind of data (NOS_DATA) has files in assets/.
#include "Camcorder.h"
#include "CctvOverlay.h"
#include "Clock.h"
#include "Credits.h"
#include "Cutscene.h"
#include "Door.h"
#include "Ending.h"
#include "EventZone.h"
#include "Flashlight.h"
#include "FloatUpDown.h"
#include "GlowSwitch.h"
#include "Hands.h"
#include "Inventory.h"
#include "Item.h"
#include "Keypad.h"
#include "LoadingScreen.h"
#include "MainMenu.h"
#include "MoveBetweenPoints.h"
#include "Music.h"
#include "NightPassing.h"
#include "Notice.h"
#include "OpenClose.h"
#include "PauseMenu.h"
#include "Pickup.h"
#include "PlayerCharacter.h"
#include "RoomSwitch.h"
#include "SaveSlot.h"
#include "ScreenOptions.h"
#include "Spin.h"
#include "Stalker.h"
#include "Subtitles.h"
// The /// comments above their fields, read by the engine's header tool when
// building: the fields' tooltips in Details.
#include "nos_field_comments.h"

NOS_GAME_CLASSES(
    NOS_CLASS(Camcorder),
    NOS_CLASS(CctvOverlay),
    NOS_CLASS(Clock),
    NOS_CLASS(Credits),
    NOS_CLASS(Cutscene),
    NOS_CLASS(Door),
    NOS_CLASS(Ending),
    NOS_CLASS(EventZone),
    NOS_CLASS(Flashlight),
    NOS_CLASS(FloatUpDown),
    NOS_CLASS(GlowSwitch),
    NOS_CLASS(Hands),
    NOS_CLASS(Inventory),
    NOS_CLASS(Keypad),
    NOS_CLASS(LoadingScreen),
    NOS_CLASS(MainMenu),
    NOS_CLASS(MoveBetweenPoints),
    NOS_CLASS(Music),
    NOS_CLASS(NightPassing),
    NOS_CLASS(Notice),
    NOS_CLASS(OpenClose),
    NOS_CLASS(PauseMenu),
    NOS_CLASS(Pickup),
    NOS_CLASS(PlayerCharacter),
    NOS_CLASS(RoomSwitch),
    NOS_CLASS(SaveSlot),
    NOS_CLASS(ScreenOptions),
    NOS_CLASS(Spin),
    NOS_CLASS(Stalker),
    NOS_CLASS(Subtitles),
    NOS_DATA(Item),
    NOS_DATA(NoticeText)
)
