#include "haiku_shim.h"

#include <Application.h>
#include <Window.h>
#include <View.h>
#include <Button.h>
#include <CheckBox.h>
#include <RadioButton.h>
#include <StringView.h>
#include <TextView.h>
#include <ScrollView.h>
#include <ScrollBar.h>
#include <Slider.h>
#include <MenuField.h>
#include <Menu.h>
#include <PopUpMenu.h>
#include <MenuItem.h>
#include <ListView.h>
#include <ListItem.h>
#include <StringItem.h>
#include <Box.h>
#include <Message.h>
#include <Font.h>
#include <GraphicsDefs.h>
#include <InterfaceDefs.h>
#include <Input.h>
#include <Cursor.h>
#include <Bitmap.h>
#include <DataIO.h>
#include <TranslationUtils.h>
#include <ControlLook.h>
#include <Alert.h>
#include <TextControl.h>
#include <ColorControl.h>
#include <StatusBar.h>
#include <MenuBar.h>
#include <SeparatorItem.h>
#include <Deskbar.h>
#include <Clipboard.h>
#include <Roster.h>
#include <Screen.h>
#include <PictureButton.h>
#include <TranslatorRoster.h>
#include <BitmapStream.h>
#include <Path.h>
#include <Directory.h>
#include <Entry.h>
#include <File.h>
#include <Node.h>
#include <NodeInfo.h>
#include <StorageDefs.h>
#include <FilePanel.h>
#include <Invoker.h>
#include <sstream>
#include <iomanip>
#include <String.h>
#include <UnicodeChar.h>

#include <algorithm>
#include <atomic>
#include <cctype>
#include <chrono>
#include <memory>
#include <cmath>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <functional>
#include <limits>
#include <mutex>
#include <thread>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace {

// ---------------------------------------------------------------------------
// Event queue
// ---------------------------------------------------------------------------

std::mutex g_queue_mutex;
std::condition_variable g_queue_cv;
std::deque<RsfHaikuEvent> g_events;

static bool rsf_event_is_droppable(int32_t kind)
{
    return kind == RSF_EV_MOUSE_MOVE || kind == RSF_EV_WAKE;
}

void enqueue_event(const RsfHaikuEvent& event)
{
    {
        std::lock_guard<std::mutex> lock(g_queue_mutex);
        if (g_events.size() >= 4096) {
            // Only high-frequency pointer/wake traffic may be evicted under
            // pressure. Lifecycle, dialog, quit, close, shortcut and menu
            // events must never be dropped.
            auto victim = std::find_if(g_events.begin(), g_events.end(),
                [](const RsfHaikuEvent& queued) {
                    return rsf_event_is_droppable(queued.kind);
                });
            if (victim != g_events.end())
                g_events.erase(victim);
        }
        g_events.push_back(event);
    }
    g_queue_cv.notify_all();
}

void enqueue_node_event(uint64_t node, uint64_t window, int32_t kind)
{
    RsfHaikuEvent event{};
    event.kind = kind;
    event.node = node;
    event.window = window;
    enqueue_event(event);
}

// ---------------------------------------------------------------------------
// Generic helpers
// ---------------------------------------------------------------------------

static inline rgb_color make_color(int32_t r, int32_t g, int32_t b,
    int32_t a = 255)
{
    rgb_color color;
    color.red = (uint8_t)std::clamp(r, 0, 255);
    color.green = (uint8_t)std::clamp(g, 0, 255);
    color.blue = (uint8_t)std::clamp(b, 0, 255);
    color.alpha = (uint8_t)std::clamp(a, 0, 255);
    return color;
}

static inline rgb_color panel_bg()
{
    return ui_color(B_PANEL_BACKGROUND_COLOR);
}

static inline rgb_color panel_fg()
{
    return ui_color(B_PANEL_TEXT_COLOR);
}

static inline rgb_color control_bg()
{
    return ui_color(B_CONTROL_BACKGROUND_COLOR);
}

static inline rgb_color control_fg()
{
    return ui_color(B_CONTROL_TEXT_COLOR);
}

static inline rgb_color control_border()
{
    return ui_color(B_CONTROL_BORDER_COLOR);
}

static inline rgb_color highlight_color()
{
    return ui_color(B_CONTROL_HIGHLIGHT_COLOR);
}

static inline rgb_color document_bg()
{
    return ui_color(B_DOCUMENT_BACKGROUND_COLOR);
}

static inline rgb_color document_fg()
{
    return ui_color(B_DOCUMENT_TEXT_COLOR);
}

static inline rgb_color link_color()
{
    return ui_color(B_LINK_TEXT_COLOR);
}

static inline rgb_color failure_color()
{
    return ui_color(B_FAILURE_COLOR);
}

static void configure_font(BFont& font, const char* family, int32_t size,
    bool bold, bool italic, bool underline, bool strike = false)
{
    if (family != nullptr && family[0] != '\0'
        && std::strcmp(family, "sans-serif") != 0
        && std::strcmp(family, "monospace") != 0) {
        font_family currentFamily;
        font_style currentStyle;
        font.GetFamilyAndStyle(&currentFamily, &currentStyle);
        if (font.SetFamilyAndStyle(family, currentStyle) != B_OK)
            font.SetFamilyAndStyle(family, "Regular");
    }
    if (size > 0)
        font.SetSize((float)size);
    uint16_t face = 0;
    if (bold)
        face |= B_BOLD_FACE;
    if (italic)
        face |= B_ITALIC_FACE;
    if (underline)
        face |= B_UNDERSCORE_FACE;
    if (strike)
        face |= B_STRIKEOUT_FACE;
    if (face == 0)
        face = B_REGULAR_FACE;
    font.SetFace(face);
}

static BFont pick_font(const char* family, int32_t size, int32_t bold,
    int32_t italic, int32_t underline)
{
    BFont font;
    if (family != nullptr && std::strcmp(family, "monospace") == 0)
        font = *be_fixed_font;
    else
        font = *be_plain_font;
    configure_font(font, family, size, bold != 0, italic != 0, underline != 0);
    return font;
}

static BBitmap* decode_png(const uint8_t* data, int32_t len)
{
    if (data == nullptr || len <= 0)
        return nullptr;
    BMemoryIO io(data, (size_t)len);
    BBitmap* bitmap = BTranslationUtils::GetBitmap(&io);
    if (bitmap != nullptr && !bitmap->IsValid()) {
        delete bitmap;
        return nullptr;
    }
    return bitmap;
}

static BBitmap* create_rgba_bitmap(const uint8_t* data, int32_t len,
    int32_t width, int32_t height)
{
    if (data == nullptr || len <= 0 || width <= 0 || height <= 0)
        return nullptr;
    if (width > 32768 || height > 32768)
        return nullptr;
    uint64_t pixels = (uint64_t)width * (uint64_t)height;
    if (pixels > std::numeric_limits<size_t>::max() / 4)
        return nullptr;
    uint64_t needed = pixels * 4;
    if (needed > (uint64_t)len)
        return nullptr;
    BBitmap* bitmap = new BBitmap(BRect(0, 0, (float)width - 1.0f,
        (float)height - 1.0f), B_RGBA32);
    if (bitmap->InitCheck() != B_OK) {
        delete bitmap;
        return nullptr;
    }
    bitmap->LockBits();
    uint8_t* dst = (uint8_t*)bitmap->Bits();
    int32_t stride = bitmap->BytesPerRow();
    const uint8_t* src = data;
    if (dst != nullptr && stride > 0) {
        for (int32_t y = 0; y < height; ++y) {
            size_t rowOffset = (size_t)y * (size_t)stride;
            uint8_t* row = dst + rowOffset;
            for (int32_t x = 0; x < width; ++x) {
                size_t px = (size_t)x * 4;
                uint8_t r = src[0], g = src[1], b = src[2], a = src[3];
                // B_RGBA32 is stored as B,G,R,A on little-endian Haiku.
                row[px + 0] = b;
                row[px + 1] = g;
                row[px + 2] = r;
                row[px + 3] = a;
                src += 4;
            }
        }
    }
    bitmap->UnlockBits();
    return bitmap;
}

static BBitmap* scale_bitmap(const BBitmap* source, int32_t size)
{
    if (source == nullptr || !source->IsValid())
        return nullptr;
    size = std::clamp(size, 1, 512);
    BRect dstBounds(0, 0, (float)size - 1.0f, (float)size - 1.0f);
    BBitmap* target = new BBitmap(dstBounds, B_RGBA32, true);
    if (target->InitCheck() != B_OK) {
        delete target;
        return nullptr;
    }
    BView* view = new BView(target->Bounds(), "rsf-scale", B_FOLLOW_NONE, 0);
    target->AddChild(view);
    target->Lock();
    view->SetDrawingMode(B_OP_ALPHA);
    view->SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
    view->DrawBitmap(source, source->Bounds(), dstBounds);
    view->Sync();
    target->Unlock();
    target->RemoveChild(view);
    delete view;
    return target;
}

static void fill_key_event(RsfHaikuEvent& event, uint64_t node,
    uint64_t window, const char* bytes, int32_t numBytes,
    const BMessage* message)
{
    event.kind = RSF_EV_KEY_DOWN;
    event.node = node;
    event.window = window;

    uint32_t mods = 0;
    int32_t rawMods = 0;
    if (message != nullptr && message->FindInt32("modifiers", &rawMods) == B_OK)
        mods = (uint32_t)rawMods;
    else
        mods = ::modifiers();

    if (mods & B_SHIFT_KEY)
        event.mods |= RSF_MOD_SHIFT;
    if (mods & B_CONTROL_KEY)
        event.mods |= RSF_MOD_CTRL;
    if (mods & B_OPTION_KEY)
        event.mods |= RSF_MOD_ALT;
    if (mods & (B_COMMAND_KEY | B_MENU_KEY))
        event.mods |= RSF_MOD_META;
    bool repeat = false;
    if (message != nullptr) {
        if (message->FindBool("is_repeat", &repeat) != B_OK) {
            int32 repeatInt = 0;
            if (message->FindInt32("is_repeat", &repeatInt) == B_OK)
                repeat = repeatInt != 0;
        }
    }
    event.flags = repeat ? 1 : 0;

    if (bytes == nullptr || numBytes <= 0) {
        event.key = RSF_KEY_CHAR;
        return;
    }

    const uint8_t first = (uint8_t)bytes[0];
    int32_t key = RSF_KEY_CHAR;
    uint32_t codepoint = 0;
    bool hasText = false;

    switch (first) {
        case B_BACKSPACE: key = RSF_KEY_BACKSPACE; break;
        case B_TAB: key = RSF_KEY_TAB; break;
        case B_RETURN: key = RSF_KEY_ENTER; break;
        case B_ESCAPE: key = RSF_KEY_ESCAPE; break;
        case B_DELETE: key = RSF_KEY_DELETE; break;
        case B_HOME: key = RSF_KEY_HOME; break;
        case B_END: key = RSF_KEY_END; break;
        case B_INSERT: key = RSF_KEY_INSERT; break;
        case B_PAGE_UP: key = RSF_KEY_PAGEUP; break;
        case B_PAGE_DOWN: key = RSF_KEY_PAGEDOWN; break;
        case B_LEFT_ARROW: key = RSF_KEY_LEFT; break;
        case B_RIGHT_ARROW: key = RSF_KEY_RIGHT; break;
        case B_UP_ARROW: key = RSF_KEY_UP; break;
        case B_DOWN_ARROW: key = RSF_KEY_DOWN; break;
        case B_FUNCTION_KEY: {
            if (numBytes >= 2) {
                int f = (int)(uint8_t)bytes[1] - (int)B_F1_KEY;
                if (f >= 0 && f <= 11)
                    key = RSF_KEY_F1 + f;
            }
            break;
        }
        default:
            if (first < 0x20) {
                key = RSF_KEY_CHAR;
            } else {
                int len = 1;
                uint32_t cp = first;
                if ((first & 0xe0) == 0xc0 && numBytes >= 2) {
                    len = 2;
                    cp = first & 0x1f;
                } else if ((first & 0xf0) == 0xe0 && numBytes >= 3) {
                    len = 3;
                    cp = first & 0x0f;
                } else if ((first & 0xf8) == 0xf0 && numBytes >= 4) {
                    len = 4;
                    cp = first & 0x07;
                }
                for (int i = 1; i < len && i < numBytes; ++i)
                    cp = (cp << 6) | ((uint8_t)bytes[i] & 0x3f);
                key = RSF_KEY_CHAR;
                codepoint = cp;
                hasText = true;
            }
            break;
    }

    event.key = key;
    event.codepoint = codepoint;
    if (hasText) {
        int32_t copy = std::min<int32_t>(numBytes, sizeof(event.text));
        std::memcpy(event.text, bytes, copy);
        event.text_len = copy;
    }
}

static int32_t mouse_button_code(int32_t buttons)
{
    if (buttons & B_PRIMARY_MOUSE_BUTTON)
        return 0;
    if (buttons & B_SECONDARY_MOUSE_BUTTON)
        return 1;
    if (buttons & B_TERTIARY_MOUSE_BUTTON)
        return 2;
    return 3;
}

static std::string format_float(double value, int32_t decimals)
{
    decimals = std::clamp(decimals, 0, 20);
    char buffer[128];
    std::snprintf(buffer, sizeof(buffer), "%.*f", (int)decimals, value);
    return std::string(buffer);
}

// ---------------------------------------------------------------------------
// Forward declarations
// ---------------------------------------------------------------------------

class RsfWindow;
class RsfContentView;
class RsfTextView;
class RsfRichTextView;
class RsfTextFieldView;
class RsfScrollBox;
class RsfListView;
class RsfSpinBoxView;
class RsfTableView;
class RsfTreeView;
class RsfNativeDialog;
class RsfProgressWindow;
struct WidgetRec;

std::unordered_map<uint64_t, RsfWindow*> g_windows;
std::unordered_map<uint64_t, RsfWindow*> g_node_windows;
std::unordered_map<uint64_t, WidgetRec> g_widgets;

struct RsfShortcutSpec {
    int32_t key = 0;
    int32_t codepoint = 0;
    uint32_t mods = 0; // bit0 ctrl, bit1 shift, bit2 alt
    uint64_t target = 0;
    std::string action;
};

struct RsfChromeAccel {
    int32_t key = 0;
    int32_t codepoint = 0;
    uint32_t mods = 0;
    uint64_t target = 0;
    std::string action;
    bool menuAction = true;
};

std::mutex g_shortcut_mutex;
std::recursive_mutex g_widgets_mutex;
std::unordered_map<uint64_t, std::vector<RsfShortcutSpec>> g_widget_shortcuts;
std::unordered_map<uint64_t, std::vector<RsfShortcutSpec>> g_window_shortcuts;
std::unordered_map<uint64_t, std::vector<RsfChromeAccel>> g_chrome_accels;
std::unordered_map<BView*, uint64_t> g_view_nodes;
BBitmap* g_window_icon_bitmap = nullptr;
std::mutex g_grid_icons_mutex;
std::vector<BBitmap*> g_retired_grid_icons;

static bool rsf_window_handle_key_message(RsfWindow* window,
    BMessage* message);
static void rsf_chrome_add_accel(uint64_t window, int32_t key,
    int32_t codepoint, uint32_t mods, uint64_t target,
    const std::string& action);
static bool rsf_parse_shortcut_text(const char* text, int32_t& key,
    int32_t& codepoint, uint32_t& mods, char& displayChar,
    uint32_t& displayMods);

struct PendingCellInfo {
    uint64_t table = 0;
    int32_t row = 0;
    int32_t column = 0;
};
static std::unordered_map<uint64_t, PendingCellInfo> g_pending_cells;

// Table/tree cell event forwarding. Implemented after the grid classes.
static bool rsf_cell_forward_mouse_down(BView* view, BPoint where);
static bool rsf_cell_forward_wheel(BView* view, const BMessage* message);
static void rsf_apply_cell_selection_state(uint64_t childNode, bool selected,
    rgb_color selectionFg, rgb_color selectionBg);
static bool rsf_widget_visible_for_cell(uint64_t node);
static rgb_color grid_contrast(rgb_color bg);

static inline uint64_t window_handle_of(const RsfWindow* window)
{
    return reinterpret_cast<uint64_t>(window);
}

// BView::Hide()/Show() adjust an internal show-level counter, so calling them
// repeatedly without a matching inverse leaves a view stuck hidden. Compare
// only the view's own explicit visibility (IsHidden(this) ignores hidden
// parents and windows) before toggling it.
static void rsf_set_view_shown(BView* view, bool visible)
{
    if (view == nullptr)
        return;
    bool shown = !view->IsHidden(view);
    if (shown == visible)
        return;
    if (visible)
        view->Show();
    else
        view->Hide();
}

// ---------------------------------------------------------------------------
// Basic custom controls
// ---------------------------------------------------------------------------

class RsfButton : public BButton {
public:
    RsfButton(uint64_t node, uint64_t window)
        : BButton(BRect(0, 0, 0, 0), "rsfusion-button", "",
              new BMessage('rsfc'), B_FOLLOW_NONE,
              B_WILL_DRAW | B_FULL_UPDATE_ON_RESIZE),
          fNode(node), fWindow(window), fSuppress(false)
    {
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fSuppress;

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (!fSuppress)
            enqueue_node_event(fNode, fWindow, RSF_EV_CLICKED);
        return B_OK;
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BButton::MessageReceived(message);
    }
};

// BStringView does not expose a virtual MessageReceived hook through our
// forwarding helpers unless we subclass it; the table uses this subclass for
// label cells so clicks/wheel pass through to the grid.
class RsfStringView : public BStringView {
public:
    RsfStringView()
        : BStringView(BRect(0, 0, 0, 0), "rsfusion-text", "")
    {
        fTextColor = panel_fg();
    }

    bool fHasBg = false;
    rgb_color fBg{};
    rgb_color fTextColor{};

    void setColors(rgb_color textColor, bool hasBg, rgb_color bg)
    {
        fTextColor = textColor;
        fHasBg = hasBg;
        fBg = bg;
        SetHighColor(textColor);
        SetViewColor(hasBg ? bg : B_TRANSPARENT_COLOR);
        SetLowColor(hasBg ? bg : B_TRANSPARENT_COLOR);
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        if (fHasBg) {
            SetDrawingMode(B_OP_COPY);
            SetHighColor(fBg);
            FillRect(Bounds());
        }
        SetHighColor(fTextColor);
        BStringView::Draw(updateRect);
    }

    void MouseDown(BPoint where) override
    {
        if (rsf_cell_forward_mouse_down(this, where))
            return;
        BStringView::MouseDown(where);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BStringView::MessageReceived(message);
    }
};

class RsfCheckBox : public BCheckBox {
public:
    RsfCheckBox(uint64_t node, uint64_t window)
        : BCheckBox(BRect(0, 0, 0, 0), "rsfusion-checkbox", "",
              new BMessage('rsch'), B_FOLLOW_NONE,
              B_WILL_DRAW | B_NAVIGABLE | B_FULL_UPDATE_ON_RESIZE),
          fNode(node), fWindow(window), fSuppress(false)
    {
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fSuppress;

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (!fSuppress) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_TOGGLED;
            event.node = fNode;
            event.window = fWindow;
            event.flags = Value() != 0 ? 1 : 0;
            enqueue_event(event);
        }
        return B_OK;
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BCheckBox::MessageReceived(message);
    }

    void SetCheckedQuiet(bool checked)
    {
        bool previous = fSuppress;
        fSuppress = true;
        BCheckBox::SetValue(checked ? B_CONTROL_ON : B_CONTROL_OFF);
        fSuppress = previous;
    }
};

class RsfRadioButton : public BRadioButton {
public:
    RsfRadioButton(uint64_t node, uint64_t window)
        : BRadioButton(BRect(0, 0, 0, 0), "rsfusion-radio", "",
              new BMessage('rsrr'), B_FOLLOW_NONE,
              B_WILL_DRAW | B_NAVIGABLE | B_FULL_UPDATE_ON_RESIZE),
          fNode(node), fWindow(window), fSuppress(false)
    {
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fSuppress;

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (!fSuppress)
            enqueue_node_event(fNode, fWindow, RSF_EV_CLICKED);
        return B_OK;
    }

    void SetValue(int32 value) override
    {
        // BRadioButton::SetValue() automatically unchecks every sibling
        // BRadioButton under the same parent view. All rsfusion widgets are
        // siblings under one RsfContentView, while radio grouping belongs to
        // the model (and is pushed via set_checked), so bypass native
        // sibling exclusion and only update this control.
        BControl::SetValue(value);
    }

    void MouseUp(BPoint where) override
    {
        bool wasTracking = IsTracking();
        bool inside = wasTracking && Bounds().Contains(where);
        bool wasOn = Value() == B_CONTROL_ON;
        // BRadioButton::MouseUp clears tracking/outline and only invokes when
        // turning an unchecked radio on. Preserve that path, but also notify
        // the model when an already-selected radio is clicked again.
        BRadioButton::MouseUp(where);
        if (wasTracking && inside && wasOn && IsEnabled())
            Invoke();
    }

    void KeyDown(const char* bytes, int32 numBytes) override
    {
        bool activate = bytes != nullptr && numBytes > 0
            && (bytes[0] == B_RETURN || bytes[0] == B_SPACE);
        bool wasOn = Value() == B_CONTROL_ON;
        // BRadioButton::KeyDown ignores Space/Return when already on; invoke
        // once more so keyboard activation reaches the controller too.
        BRadioButton::KeyDown(bytes, numBytes);
        if (activate && wasOn && IsEnabled())
            Invoke();
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BRadioButton::MessageReceived(message);
    }

    void SetCheckedQuiet(bool checked)
    {
        bool previous = fSuppress;
        fSuppress = true;
        SetValue(checked ? B_CONTROL_ON : B_CONTROL_OFF);
        fSuppress = previous;
    }
};

class RsfLinkView : public BView {
public:
    RsfLinkView(uint64_t node, uint64_t window)
        : BView(BRect(0, 0, 0, 0), "rsfusion-link", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    std::string fText;
    std::string fHref;
    int32_t fAlign = 0;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};
    bool fEnabled = true;

    void setText(const std::string& text)
    {
        if (fText == text)
            return;
        fText = text;
        Invalidate();
    }

    void setAlign(int32_t align)
    {
        if (fAlign == align)
            return;
        fAlign = align;
        Invalidate();
    }

    void setColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fFg = fg;
        fHasBg = hasBg;
        fBg = bg;
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        if (fHasBg) {
            SetHighColor(fBg);
            FillRect(bounds);
        }
        BFont font(*be_plain_font);
        SetFont(&font);
        font_height fh{};
        font.GetHeight(&fh);
        float x = 2.0f;
        if (fAlign == 1)
            x = std::max(2.0f, bounds.Width() - 2.0f - font.StringWidth(fText.c_str()));
        else if (fAlign == 2)
            x = std::max(2.0f, (bounds.Width() - font.StringWidth(fText.c_str())) / 2.0f);
        float baseline = std::round((bounds.Height() + fh.ascent - fh.descent) / 2.0f);
        rgb_color color = fHasFg ? fFg : link_color();
        if (!fEnabled)
            color.alpha = 160;
        SetHighColor(color);
        DrawString(fText.c_str(), BPoint(x, baseline));
        float width = font.StringWidth(fText.c_str());
        SetPenSize(1.0f);
        StrokeLine(BPoint(x, baseline + 1.5f),
            BPoint(x + width, baseline + 1.5f));
    }

    void MouseUp(BPoint where) override
    {
        (void)where;
        if (fEnabled)
            enqueue_node_event(fNode, fWindow, RSF_EV_CLICKED);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BView::MessageReceived(message);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        BFont font(*be_plain_font);
        font_height fh{};
        font.GetHeight(&fh);
        if (width != nullptr)
            *width = std::ceil(font.StringWidth(fText.c_str())) + 4.0f;
        if (height != nullptr)
            *height = std::ceil(fh.ascent + fh.descent + fh.leading);
    }
};

class RsfImageView : public BView {
public:
    RsfImageView(uint64_t node, uint64_t window)
        : BView(BRect(0, 0, 0, 0), "rsfusion-image", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
    }

    ~RsfImageView() override
    {
        delete fBitmap;
    }

    uint64_t fNode;
    uint64_t fWindow;
    BBitmap* fBitmap = nullptr;
    std::string fFallback;
    int32_t fAlign = 0;
    bool fHasBg = false;
    rgb_color fBg{};
    bool fHasFg = false;
    rgb_color fFg{};

    void setBitmap(BBitmap* bitmap)
    {
        if (fBitmap != nullptr)
            delete fBitmap;
        fBitmap = bitmap;
        Invalidate();
    }

    void setFallback(const std::string& text)
    {
        if (fFallback == text)
            return;
        fFallback = text;
        Invalidate();
    }

    void setAlign(int32_t align)
    {
        fAlign = align;
        Invalidate();
    }

    void setColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fFg = fg;
        fHasBg = hasBg;
        fBg = bg;
        Invalidate();
    }

    void MouseDown(BPoint where) override
    {
        if (rsf_cell_forward_mouse_down(this, where))
            return;
        BView::MouseDown(where);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BView::MessageReceived(message);
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        if (fHasBg) {
            SetHighColor(fBg);
            FillRect(bounds);
        }
        if (fBitmap != nullptr && fBitmap->IsValid()) {
            float bw = fBitmap->Bounds().Width() + 1.0f;
            float bh = fBitmap->Bounds().Height() + 1.0f;
            float scale = 1.0f;
            if (bw > bounds.Width() || bh > bounds.Height()) {
                scale = std::min(bounds.Width() / bw, bounds.Height() / bh);
            }
            float dw = bw * scale;
            float dh = bh * scale;
            float x = 0.0f;
            if (fAlign == 1)
                x = bounds.Width() - dw;
            else if (fAlign == 2)
                x = (bounds.Width() - dw) / 2.0f;
            float y = (bounds.Height() - dh) / 2.0f;
            SetDrawingMode(B_OP_ALPHA);
            SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
            DrawBitmap(fBitmap, fBitmap->Bounds(),
                BRect(x, y, x + dw - 1.0f, y + dh - 1.0f));
            SetDrawingMode(B_OP_COPY);
        } else if (!fFallback.empty()) {
            BFont font(*be_plain_font);
            SetFont(&font);
            font_height fh{};
            font.GetHeight(&fh);
            float width = font.StringWidth(fFallback.c_str());
            float x = 2.0f;
            if (fAlign == 1)
                x = std::max(2.0f, bounds.Width() - 2.0f - width);
            else if (fAlign == 2)
                x = std::max(2.0f, (bounds.Width() - width) / 2.0f);
            float baseline = std::round((bounds.Height() + fh.ascent - fh.descent) / 2.0f);
            SetHighColor(fHasFg ? fFg : panel_fg());
            DrawString(fFallback.c_str(), BPoint(x, baseline));
        }
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (fBitmap != nullptr && fBitmap->IsValid()) {
            if (width != nullptr)
                *width = fBitmap->Bounds().Width() + 1.0f;
            if (height != nullptr)
                *height = fBitmap->Bounds().Height() + 1.0f;
            return;
        }
        BFont font(*be_plain_font);
        font_height fh{};
        font.GetHeight(&fh);
        if (width != nullptr)
            *width = std::ceil(font.StringWidth(fFallback.c_str())) + 4.0f;
        if (height != nullptr)
            *height = std::ceil(fh.ascent + fh.descent + fh.leading);
    }
};

class RsfLineView : public BView {
public:
    RsfLineView(uint64_t node, uint64_t window, bool horizontal)
        : BView(BRect(0, 0, 0, 0), "rsfusion-line", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fNode(node), fWindow(window), fHorizontal(horizontal)
    {
        SetViewColor(panel_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fHorizontal;
    bool fHasFg = false;
    rgb_color fFg{};

    void setColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fFg = fg;
        SetViewColor(hasBg ? bg : panel_bg());
        SetLowColor(hasBg ? bg : panel_bg());
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        BRect bounds = Bounds();
        rgb_color color = fHasFg ? fFg : control_border();
        color.alpha = 255;
        SetHighColor(color);
        SetPenSize(1.0f);
        if (fHorizontal) {
            float y = std::floor(bounds.Height() / 2.0f);
            StrokeLine(BPoint(0.0f, y), BPoint(bounds.Width(), y));
        } else {
            float x = std::floor(bounds.Width() / 2.0f);
            StrokeLine(BPoint(x, 0.0f), BPoint(x, bounds.Height()));
        }
    }

    void MouseDown(BPoint where) override
    {
        if (rsf_cell_forward_mouse_down(this, where))
            return;
        BView::MouseDown(where);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BView::MessageReceived(message);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (fHorizontal) {
            if (width != nullptr)
                *width = 0.0f;
            if (height != nullptr)
                *height = 1.0f;
        } else {
            if (width != nullptr)
                *width = 1.0f;
            if (height != nullptr)
                *height = 0.0f;
        }
    }
};

class RsfPanelView : public BView {
public:
    RsfPanelView(uint64_t node, uint64_t window, bool drawFill)
        : BView(BRect(0, 0, 0, 0), "rsfusion-panel", B_FOLLOW_NONE,
              drawFill ? B_WILL_DRAW : 0),
          fNode(node), fWindow(window), fDrawFill(drawFill)
    {
        if (drawFill)
            SetViewColor(panel_bg());
        else
            SetViewColor(panel_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fDrawFill;
    bool fHasBg = false;
    bool fHasFg = false;
    rgb_color fBg{};
    rgb_color fFg{};

    void setColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fFg = fg;
        fHasBg = hasBg;
        fBg = bg;
        SetViewColor(hasBg ? bg : panel_bg());
        SetLowColor(hasBg ? bg : panel_bg());
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        if (fHasBg) {
            SetDrawingMode(B_OP_COPY);
            SetHighColor(fBg);
            FillRect(Bounds());
        } else if (fDrawFill) {
            // no explicit background: panel background shows through
        }
    }

    BView* ForwardTarget(BPoint where)
    {
        BView* parent = Parent();
        if (parent == nullptr)
            return nullptr;
        BPoint parentPoint = ConvertToParent(where);
        int32 count = parent->CountChildren();
        for (int32 i = count - 1; i >= 0; --i) {
            BView* sibling = parent->ChildAt(i);
            if (sibling == nullptr || sibling == this || sibling->IsHidden())
                continue;
            // Never bounce events between overlapping transparent panel
            // siblings: that forms an unbounded forwarding cycle when two
            // container panels share the same frame.
            if (dynamic_cast<RsfPanelView*>(sibling) != nullptr)
                continue;
            BRect frame = sibling->Frame();
            if (frame.Width() <= 0.0f || frame.Height() <= 0.0f)
                continue;
            if (!frame.Contains(parentPoint))
                continue;
            return sibling;
        }
        return nullptr;
    }

    void ForwardMouseDown(BPoint where)
    {
        if (BView* target = ForwardTarget(where)) {
            BPoint parentPoint = ConvertToParent(where);
            target->MouseDown(target->ConvertFromParent(parentPoint));
        }
    }

    void MouseDown(BPoint where) override
    {
        if (rsf_cell_forward_mouse_down(this, where))
            return;
        ForwardMouseDown(where);
    }

    void MouseUp(BPoint where) override
    {
        if (BView* target = ForwardTarget(where)) {
            BPoint parentPoint = ConvertToParent(where);
            target->MouseUp(target->ConvertFromParent(parentPoint));
        }
    }

    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override
    {
        if (BView* target = ForwardTarget(where)) {
            BPoint parentPoint = ConvertToParent(where);
            target->MouseMoved(target->ConvertFromParent(parentPoint), transit,
                drag);
            return;
        }
        BView::MouseMoved(where, transit, drag);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED) {
            if (rsf_cell_forward_wheel(this, message))
                return;
            BPoint where;
            uint32 buttons = 0;
            GetMouse(&where, &buttons, false);
            if (BView* target = ForwardTarget(where)) {
                target->MessageReceived(message);
                return;
            }
        }
        BView::MessageReceived(message);
    }
};

// ---------------------------------------------------------------------------
// Text views
// ---------------------------------------------------------------------------

class RsfTextView : public BTextView {
public:
    RsfTextView(BRect frame, uint64_t node, uint64_t window, bool singleLine,
        bool rich)
        : BTextView(frame, "rsfusion-text", BRect(0, 0,
              std::max(0.0f, frame.Width() - 1.0f),
              std::max(0.0f, frame.Height() - 1.0f)),
              B_FOLLOW_ALL, B_WILL_DRAW | B_PULSE_NEEDED),
          fNode(node), fWindow(window), fSingleLine(singleLine), fRich(rich)
    {
        SetStylable(rich);
        SetWordWrap(!singleLine);
        SetDoesUndo(true);
        SetViewColor(document_bg());
        SetLowColor(document_bg());
        SetHighColor(document_fg());
        BFont font(*be_plain_font);
        rgb_color color = document_fg();
        SetFontAndColor(&font, B_FONT_ALL, &color);
        ApplyTextRect();
    }

    ~RsfTextView() override = default;

    uint64_t fNode;
    uint64_t fWindow;
    bool fSingleLine;
    bool fRich;
    bool fSuppress = false;
    bool fApplying = false;
    bool fWasFocus = false;
    std::string fPlaceholder;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};
    int32_t fInset = 2;

    void ApplyTextRect()
    {
        BRect bounds = Bounds();
        float inset = (float)fInset;
        BRect rect(inset, inset,
            std::max(inset, bounds.Width() - inset),
            std::max(inset, bounds.Height() - inset));
        SetTextRect(rect);
    }

    void FrameResized(float width, float height) override
    {
        BTextView::FrameResized(width, height);
        ApplyTextRect();
    }

    void SetPlaceholder(const std::string& text)
    {
        if (fPlaceholder == text)
            return;
        fPlaceholder = text;
        Invalidate();
    }

    void SetTextQuiet(const std::string& text)
    {
        bool previous = fSuppress;
        fSuppress = true;
        SetText(text.c_str());
        fSuppress = previous;
        Invalidate();
    }

    virtual void SetTextColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fHasBg = hasBg;
        fFg = fg;
        fBg = bg;
        if (hasBg) {
            SetViewColor(bg);
            SetLowColor(bg);
        }
        if (hasFg && !fRich) {
            BFont font(*be_plain_font);
            SetFontAndColor(&font, B_FONT_ALL, &fg);
            SetHighColor(fg);
        }
        Invalidate();
    }

    void SetEnabledState(bool enabled)
    {
        MakeEditable(enabled);
        MakeSelectable(enabled);
    }

    void Draw(BRect updateRect) override
    {
        BTextView::Draw(updateRect);
        if (!fRich && !fPlaceholder.empty() && TextLength() == 0) {
            BFont font(*be_plain_font);
            rgb_color color = fHasFg ? fFg : ui_color(B_PANEL_TEXT_COLOR);
            color.alpha = 130;
            SetHighColor(color);
            SetFont(&font);
            font_height fh{};
            font.GetHeight(&fh);
            BRect bounds = Bounds();
            float x = (float)fInset + 4.0f;
            float baseline;
            if (fSingleLine) {
                baseline = std::round((bounds.Height() + fh.ascent - fh.descent) / 2.0f);
            } else {
                baseline = (float)fInset + 4.0f + fh.ascent;
            }
            SetDrawingMode(B_OP_COPY);
            DrawString(fPlaceholder.c_str(), BPoint(x, baseline));
        }
    }

    void KeyDown(const char* bytes, int32_t numBytes) override
    {
        if (fSingleLine && bytes != nullptr && numBytes > 0) {
            uint8_t c = (uint8_t)bytes[0];
            if (c == B_RETURN || c == '\r') {
                enqueue_node_event(fNode, fWindow, RSF_EV_COMMIT);
                return;
            }
            if (c == B_TAB) {
                return;
            }
        }
        BTextView::KeyDown(bytes, numBytes);
    }

    void MakeFocus(bool focused = true) override
    {
        bool was = fWasFocus;
        BTextView::MakeFocus(focused);
        fWasFocus = focused;
        if (!focused && was && fSingleLine && !fApplying && !fSuppress)
            enqueue_node_event(fNode, fWindow, RSF_EV_COMMIT);
    }

    void InsertText(const char* text, int32_t length, int32_t offset,
        const text_run_array* runs) override
    {
        BTextView::InsertText(text, length, offset, runs);
        if (!fSuppress && !fApplying)
            onEdited();
        Invalidate();
    }

    void DeleteText(int32_t fromOffset, int32_t toOffset) override
    {
        BTextView::DeleteText(fromOffset, toOffset);
        if (!fSuppress && !fApplying)
            onEdited();
        Invalidate();
    }

    virtual void onEdited()
    {
        enqueue_node_event(fNode, fWindow,
            fRich ? RSF_EV_RICH_CHANGED : RSF_EV_TEXT_CHANGED);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = fSingleLine ? 120.0f : 180.0f;
        if (height != nullptr)
            *height = fSingleLine ? 24.0f : 90.0f;
    }
};

struct RichSpan {
    int32_t start = 0;
    int32_t end = 0;
    int32_t flags = 0;
    int32_t heading = 0;
    std::string href;
};

class RsfRichTextView : public RsfTextView {
public:
    RsfRichTextView(BRect frame, uint64_t node, uint64_t window)
        : RsfTextView(frame, node, window, false, true)
    {
        fInset = 4;
        ApplyTextRect();
    }

    std::vector<RichSpan> fSpans;
    bool fHasBaseColor = false;
    rgb_color fBaseColor{};

    void SetTextColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg) override
    {
        if (hasFg) {
            fHasBaseColor = true;
            fBaseColor = fg;
        }
        RsfTextView::SetTextColors(hasFg, fg, hasBg, bg);
        if (hasFg && TextLength() > 0)
            applyStyles();
        Invalidate();
    }

    void setRichHtml(const char* text, int32_t textLen,
        const RsfHaikuRichRun* runs, int32_t runCount, const char* hrefBuf,
        int32_t hrefLen)
    {
        fApplying = true;
        fSuppress = true;
        fSpans.clear();
        std::string value;
        if (text != nullptr && textLen > 0)
            value.assign(text, (size_t)textLen);
        SetText(value.c_str());
        int32_t total = TextLength();
        if (runs != nullptr && runCount > 0 && runCount <= 1000000) {
            fSpans.reserve((size_t)runCount);
            for (int32_t i = 0; i < runCount; ++i) {
                RichSpan span;
                span.start = std::clamp(runs[i].start, 0, total);
                span.end = std::clamp(runs[i].end, span.start, total);
                span.flags = runs[i].flags;
                span.heading = runs[i].heading;
                int64_t hrefOff = runs[i].href_off;
                int64_t hrefLenRun = runs[i].href_len;
                if (hrefLenRun > 0 && hrefOff >= 0 && hrefLen >= 0
                    && hrefBuf != nullptr && hrefOff <= (int64_t)hrefLen
                    && hrefLenRun <= (int64_t)hrefLen - hrefOff) {
                    span.href.assign(hrefBuf + hrefOff,
                        (size_t)hrefLenRun);
                }
                fSpans.push_back(span);
            }
        }
        applyStyles();
        fApplying = false;
        fSuppress = false;
        Invalidate();
    }

    void applyStyles()
    {
        BFont baseFont(*be_plain_font);
        rgb_color baseColor = fHasBaseColor ? fBaseColor : document_fg();
        if (TextLength() > 0)
            SetFontAndColor(&baseFont, B_FONT_ALL, &baseColor);
        for (const RichSpan& span : fSpans) {
            if (span.end <= span.start)
                continue;
            if (span.flags & 16)
                continue;
            bool bold = (span.flags & 1) != 0 || span.heading >= 1;
            bool italic = (span.flags & 2) != 0;
            bool underline = (span.flags & 4) != 0 || !span.href.empty();
            bool strike = (span.flags & 8) != 0;
            BFont font(*be_plain_font);
            float scale = 1.0f;
            if (span.heading == 1)
                scale = 1.7f;
            else if (span.heading == 2)
                scale = 1.4f;
            else if (span.heading == 3)
                scale = 1.2f;
            if (scale != 1.0f)
                font.SetSize(be_plain_font->Size() * scale);
            uint16_t face = 0;
            if (bold)
                face |= B_BOLD_FACE;
            if (italic)
                face |= B_ITALIC_FACE;
            if (underline)
                face |= B_UNDERSCORE_FACE;
            if (strike)
                face |= B_STRIKEOUT_FACE;
            if (face == 0)
                face = B_REGULAR_FACE;
            font.SetFace(face);
            rgb_color color = !span.href.empty() ? link_color() : baseColor;
            SetFontAndColor(span.start, span.end, &font, B_FONT_ALL, &color);
        }
    }

    void onEdited() override
    {
        enqueue_node_event(fNode, fWindow, RSF_EV_RICH_CHANGED);
    }

    void InsertText(const char* text, int32_t length, int32_t offset,
        const text_run_array* runs) override
    {
        RsfTextView::InsertText(text, length, offset, runs);
        if (fApplying)
            return;
        if (length <= 0)
            return;
        for (RichSpan& span : fSpans) {
            if (span.end <= offset) {
                continue;
            } else if (span.start <= offset && offset < span.end) {
                span.end += length;
            } else {
                span.start += length;
                span.end += length;
            }
        }
    }

    void DeleteText(int32_t fromOffset, int32_t toOffset) override
    {
        RsfTextView::DeleteText(fromOffset, toOffset);
        if (fApplying || toOffset <= fromOffset)
            return;
        int32_t removed = toOffset - fromOffset;
        std::vector<RichSpan> next;
        for (RichSpan span : fSpans) {
            if (span.end <= fromOffset) {
                next.push_back(span);
            } else if (span.start >= toOffset) {
                span.start -= removed;
                span.end -= removed;
                if (span.end > span.start)
                    next.push_back(span);
            } else {
                int32_t newStart = span.start < fromOffset ? span.start : fromOffset;
                int32_t newEnd = span.end > toOffset ? span.end - removed : fromOffset;
                if (newEnd > newStart) {
                    span.start = newStart;
                    span.end = newEnd;
                    next.push_back(span);
                }
            }
        }
        fSpans.swap(next);
    }

    struct StyleAt {
        bool bold = false;
        bool italic = false;
        bool underline = false;
        bool strike = false;
        bool softBreak = false;
        int32_t heading = 0;
        std::string href;
    };

    StyleAt styleAt(int32_t offset) const
    {
        StyleAt style;
        for (const RichSpan& span : fSpans) {
            if (offset < span.start || offset >= span.end)
                continue;
            if (span.flags & 16) {
                style.softBreak = true;
                continue;
            }
            if (span.flags & 1) style.bold = true;
            if (span.flags & 2) style.italic = true;
            if (span.flags & 4) style.underline = true;
            if (span.flags & 8) style.strike = true;
            if (span.heading >= 1 && span.heading <= 3)
                style.heading = span.heading;
            if (!span.href.empty())
                style.href = span.href;
        }
        return style;
    }

    static void escapeText(std::string& out, const char* text, int len)
    {
        for (int i = 0; i < len; ++i) {
            switch (text[i]) {
                case '&': out += "&amp;"; break;
                case '<': out += "&lt;"; break;
                case '>': out += "&gt;"; break;
                default: out.push_back(text[i]); break;
            }
        }
    }

    static void escapeAttr(std::string& out, const std::string& text)
    {
        for (char c : text) {
            switch (c) {
                case '&': out += "&amp;"; break;
                case '"': out += "&quot;"; break;
                case '<': out += "&lt;"; break;
                case '>': out += "&gt;"; break;
                default: out.push_back(c); break;
            }
        }
    }

    static bool inlineEqual(const StyleAt& a, const StyleAt& b)
    {
        return a.bold == b.bold && a.italic == b.italic
            && a.underline == b.underline && a.strike == b.strike
            && a.href == b.href;
    }

    static void closeInline(std::string& out, const StyleAt& style)
    {
        if (!style.href.empty()) out += "</a>";
        if (style.strike) out += "</s>";
        if (style.underline) out += "</u>";
        if (style.italic) out += "</i>";
        if (style.bold) out += "</b>";
    }

    static void openInline(std::string& out, const StyleAt& style)
    {
        if (style.bold) out += "<b>";
        if (style.italic) out += "<i>";
        if (style.underline) out += "<u>";
        if (style.strike) out += "<s>";
        if (!style.href.empty()) {
            out += "<a href=\"";
            escapeAttr(out, style.href);
            out += "\">";
        }
    }

    std::string serializeHtml() const
    {
        const char* text = Text();
        int32_t length = TextLength();
        if (text == nullptr || length == 0)
            return "";
        std::string out;
        bool blockOpen = false;
        int32_t heading = 0;
        StyleAt current;
        bool inlineOpen = false;
        bool atLineStart = true;
        char lastChar = 0;
        int32_t offset = 0;
        while (offset < length) {
            StyleAt style = styleAt(offset);
            if (!blockOpen) {
                heading = (style.heading >= 1 && style.heading <= 3)
                    ? style.heading : 0;
                if (heading >= 1) {
                    out += "<h" + std::to_string(heading) + ">";
                } else {
                    out += "<p>";
                }
                blockOpen = true;
            }
            unsigned char byte = (unsigned char)text[offset];
            if (byte == '\n') {
                int32_t savedOffset = offset;
                style = styleAt(savedOffset);
                bool soft = style.softBreak;
                if (inlineOpen) {
                    closeInline(out, current);
                    inlineOpen = false;
                }
                current = StyleAt{};
                if (soft) {
                    out += "<br>";
                    atLineStart = true;
                    lastChar = 0;
                } else {
                    if (heading >= 1)
                        out += "</h" + std::to_string(heading) + ">";
                    else
                        out += "</p>";
                    blockOpen = false;
                    atLineStart = true;
                    lastChar = '\n';
                }
                ++offset;
                continue;
            }
            if (!inlineOpen || !inlineEqual(current, style)) {
                if (inlineOpen) {
                    closeInline(out, current);
                    inlineOpen = false;
                }
                current = style;
                openInline(out, current);
                inlineOpen = true;
            }
            // Copy one UTF-8 character (byte sequence).
            int charLen = 1;
            if ((byte & 0xe0) == 0xc0) charLen = 2;
            else if ((byte & 0xf0) == 0xe0) charLen = 3;
            else if ((byte & 0xf8) == 0xf0) charLen = 4;
            charLen = std::min(charLen, length - offset);
            escapeText(out, text + offset, charLen);
            atLineStart = false;
            lastChar = 'x';
            offset += charLen;
        }
        if (blockOpen) {
            if (inlineOpen)
                closeInline(out, current);
            if (heading >= 1)
                out += "</h" + std::to_string(heading) + ">";
            else
                out += "</p>";
        }
        if (lastChar == '\n' && !blockOpen)
            out += "<p></p>";
        return out;
    }
};

class RsfTextFieldView : public BView {
public:
    RsfTextFieldView(BRect frame, uint64_t node, uint64_t window,
        bool singleLine = true)
        : BView(frame, "rsfusion-field", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window)
    {
        SetViewColor(control_bg());
        fText = new RsfTextView(BRect(frame.left + 4, frame.top + 2,
            frame.right - 4, frame.bottom - 2), node, window, singleLine, false);
        fText->SetViewColor(control_bg());
        AddChild(fText);
        LayoutView();
    }

    ~RsfTextFieldView() override
    {
        delete fLeadingIcon;
    }

    uint64_t fNode;
    uint64_t fWindow;
    RsfTextView* fText = nullptr;
    BBitmap* fLeadingIcon = nullptr;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};
    bool fEnabled = true;

    void LayoutView()
    {
        if (fText == nullptr)
            return;
        BRect bounds = Bounds();
        float left = fLeadingIcon != nullptr ? 22.0f : 4.0f;
        float right = std::max(left + 1.0f, bounds.Width() - 4.0f);
        float bottom = std::max(2.0f, bounds.Height() - 2.0f);
        fText->MoveTo(left, 2.0f);
        fText->ResizeTo(right - left, std::max(1.0f, bottom - 2.0f));
    }

    void FrameResized(float width, float height) override
    {
        (void)width;
        (void)height;
        LayoutView();
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        rgb_color bg = fHasBg ? fBg : control_bg();
        rgb_color border = control_border();
        border.alpha = 255;
        SetHighColor(bg);
        FillRect(bounds);
        SetHighColor(border);
        SetPenSize(1.0f);
        StrokeRect(BRect(0.5f, 0.5f, bounds.Width() - 0.5f,
            bounds.Height() - 0.5f));
        if (fLeadingIcon != nullptr && fLeadingIcon->IsValid()) {
            float iconSize = 16.0f;
            float x = 4.0f;
            float y = std::round((bounds.Height() - iconSize) / 2.0f);
            SetDrawingMode(B_OP_ALPHA);
            SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
            DrawBitmap(fLeadingIcon, fLeadingIcon->Bounds(),
                BRect(x, y, x + iconSize - 1.0f, y + iconSize - 1.0f));
            SetDrawingMode(B_OP_COPY);
        }
    }

    void MouseDown(BPoint where) override
    {
        (void)where;
        if (fEnabled && fText != nullptr)
            fText->MakeFocus(true);
    }

    void MakeFocus(bool focused = true) override
    {
        BView::MakeFocus(focused);
        if (fText != nullptr)
            fText->MakeFocus(focused);
    }

    void SetTextQuiet(const std::string& text)
    {
        if (fText != nullptr)
            fText->SetTextQuiet(text);
    }

    std::string TextValue() const
    {
        if (fText == nullptr || fText->Text() == nullptr)
            return "";
        return std::string(fText->Text());
    }

    void SetPlaceholder(const std::string& text)
    {
        if (fText != nullptr)
            fText->SetPlaceholder(text);
    }

    void SetPassword(bool password)
    {
        if (fText != nullptr)
            fText->HideTyping(password);
    }

    void SetSelRange(int32_t start, int32_t end)
    {
        if (fText != nullptr)
            fText->Select(start, end);
    }

    void SetEnabledState(bool enabled)
    {
        fEnabled = enabled;
        if (fText != nullptr)
            fText->SetEnabledState(enabled);
        Invalidate();
    }

    void SetColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fHasBg = hasBg;
        fFg = fg;
        fBg = bg;
        if (fText != nullptr)
            fText->SetTextColors(hasFg, fg, hasBg, bg);
        Invalidate();
    }

    void SetLeadingIcon(BBitmap* bitmap)
    {
        if (fLeadingIcon != nullptr)
            delete fLeadingIcon;
        fLeadingIcon = bitmap;
        LayoutView();
        Invalidate();
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = fLeadingIcon != nullptr ? 140.0f : 120.0f;
        if (height != nullptr)
            *height = 24.0f;
    }
};

class RsfScrollBox : public BView {
public:
    RsfScrollBox(BRect frame, uint64_t node, uint64_t window, BView* text,
        bool rich)
        : BView(frame, "rsfusion-scroll-host", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
        BScrollView* scroll = new BScrollView("rsfusion-scroll", text,
            B_FOLLOW_NONE, 0, false, true,
            B_FANCY_BORDER);
        scroll->MoveTo(0, 0);
        scroll->ResizeTo(std::max(1.0f, frame.Width()),
            std::max(1.0f, frame.Height()));
        AddChild(scroll);
        fScroll = scroll;
        (void)rich;
    }

    uint64_t fNode;
    uint64_t fWindow;
    BScrollView* fScroll = nullptr;

    void FrameResized(float width, float height) override
    {
        (void)width;
        (void)height;
        if (fScroll != nullptr) {
            BRect bounds = Bounds();
            fScroll->MoveTo(0, 0);
            fScroll->ResizeTo(std::max(1.0f, bounds.Width()),
                std::max(1.0f, bounds.Height()));
        }
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 180.0f;
        if (height != nullptr)
            *height = 90.0f;
    }
};

class RsfListView : public BListView {
public:
    RsfListView(BRect frame, uint64_t node, uint64_t window)
        : BListView(frame, "rsfusion-list", B_SINGLE_SELECTION_LIST,
              B_FOLLOW_ALL, B_WILL_DRAW | B_NAVIGABLE | B_FRAME_EVENTS),
          fNode(node), fWindow(window)
    {
        SetViewColor(document_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fSuppress = false;
    bool fFilling = false;

    void SelectionChanged() override
    {
        BListView::SelectionChanged();
        if (!fSuppress && !fFilling)
            enqueue_node_event(fNode, fWindow, RSF_EV_SELECTION_CHANGED);
    }

    void SetOptions(const std::vector<std::string>& options)
    {
        fSuppress = true;
        fFilling = true;
        MakeEmpty();
        for (const std::string& option : options) {
            BStringItem* item = new BStringItem(option.c_str());
            AddItem(item);
        }
        fFilling = false;
        fSuppress = false;
    }

    void SetSelectionRows(const int32_t* rows, int32_t count)
    {
        fSuppress = true;
        DeselectAll();
        if (rows != nullptr && count > 0) {
            int32_t index = rows[0];
            if (index >= 0 && index < CountItems())
                Select(index);
        }
        fSuppress = false;
    }

    int32_t SelectedRow() const
    {
        return CurrentSelection(0);
    }

    void SetEnabledState(bool enabled)
    {
        SetFlags(enabled ? (Flags() | B_NAVIGABLE)
                         : (Flags() & ~B_NAVIGABLE));
        SetViewColor(enabled ? document_bg() : panel_bg());
        Invalidate();
    }

    void SetColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        if (hasBg) {
            SetViewColor(bg);
            SetLowColor(bg);
        }
        if (hasFg)
            SetHighColor(fg);
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        BListView::Draw(updateRect);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 180.0f;
        if (height != nullptr)
            *height = 90.0f;
    }
};

// ---------------------------------------------------------------------------
// Table / Tree owner-drawn grid helpers
// ---------------------------------------------------------------------------

struct RsfGridColumn {
    std::string title;
    int32_t weight = 1;
    int32_t width = 0;
    int32_t align = 0; // 0 left, 1 right, 2 center
};

struct RsfGridCellMarkup {
    std::string text;
    std::string icon;
    bool hasFg = false;
    rgb_color fg{};
    bool hasBg = false;
    rgb_color bg{};
    bool bold = false;
    int32_t align = -1;
    int32_t progress = -1;
    bool disabled = false;
    int32_t rowheight = 0;
};

static std::unordered_map<std::string, BBitmap*> g_grid_icons;

static rgb_color grid_default_bg()
{
    return ui_color(B_DOCUMENT_BACKGROUND_COLOR);
}

static rgb_color grid_default_fg()
{
    return ui_color(B_DOCUMENT_TEXT_COLOR);
}

static rgb_color grid_contrast(rgb_color bg)
{
    auto linear = [](uint8_t v) -> float {
        float s = (float)v / 255.0f;
        return s <= 0.03928f ? s / 12.92f
            : std::pow((s + 0.055f) / 1.055f, 2.4f);
    };
    float lum = 0.2126f * linear(bg.red) + 0.7152f * linear(bg.green)
        + 0.0722f * linear(bg.blue);
    // Relative luminance where black and white have equal WCAG contrast is
    // sqrt(1.05 * 0.05) - 0.05, about 0.179.
    return lum > 0.179f ? make_color(0, 0, 0) : make_color(255, 255, 255);
}

static rgb_color grid_contrast_text(rgb_color bg)
{
    return grid_contrast(bg);
}

static rgb_color grid_blend(rgb_color a, rgb_color b, float aWeight)
{
    float w = std::clamp(aWeight, 0.0f, 1.0f);
    rgb_color out;
    out.red = (uint8_t)std::lround(a.red * w + b.red * (1.0f - w));
    out.green = (uint8_t)std::lround(a.green * w + b.green * (1.0f - w));
    out.blue = (uint8_t)std::lround(a.blue * w + b.blue * (1.0f - w));
    out.alpha = 255;
    return out;
}

static std::string grid_trim(const std::string& s)
{
    size_t a = 0;
    size_t b = s.size();
    while (a < b && std::isspace((unsigned char)s[a]))
        ++a;
    while (b > a && std::isspace((unsigned char)s[b - 1]))
        --b;
    return s.substr(a, b - a);
}

static bool grid_parse_hex_color(const std::string& raw, rgb_color* out)
{
    std::string v = grid_trim(raw);
    if (v.empty())
        return false;
    if (!v.empty() && v[0] == '#')
        v = v.substr(1);
    if (v.size() == 8)
        v = v.substr(2);
    if (v.size() != 6)
        return false;
    auto hex = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    int r0 = hex(v[0]), r1 = hex(v[1]);
    int g0 = hex(v[2]), g1 = hex(v[3]);
    int b0 = hex(v[4]), b1 = hex(v[5]);
    if (r0 < 0 || r1 < 0 || g0 < 0 || g1 < 0 || b0 < 0 || b1 < 0)
        return false;
    *out = make_color(r0 * 16 + r1, g0 * 16 + g1, b0 * 16 + b1);
    return true;
}

static int32_t grid_parse_align(const std::string& value)
{
    std::string v = grid_trim(value);
    if (v == "right")
        return 1;
    if (v == "center")
        return 2;
    return 0;
}

static RsfGridCellMarkup grid_parse_markup(const std::string& raw)
{
    RsfGridCellMarkup m;
    m.text = raw;
    if (raw.size() < 2 || raw[0] != '\x01')
        return m;
    size_t end = raw.find('\x02', 1);
    if (end == std::string::npos)
        return m;
    m.text = raw.substr(end + 1);
    std::string spec = raw.substr(1, end - 1);
    size_t pos = 0;
    while (pos <= spec.size()) {
        size_t semi = spec.find(';', pos);
        std::string part = semi == std::string::npos
            ? spec.substr(pos) : spec.substr(pos, semi - pos);
        if (!part.empty()) {
            size_t eq = part.find('=');
            if (eq != std::string::npos) {
                std::string key = grid_trim(part.substr(0, eq));
                std::string value = grid_trim(part.substr(eq + 1));
                if (key == "icon") {
                    m.icon = value;
                } else if (key == "fg") {
                    rgb_color c{};
                    if (grid_parse_hex_color(value, &c)) {
                        m.fg = c;
                        m.hasFg = true;
                    }
                } else if (key == "bg") {
                    rgb_color c{};
                    if (grid_parse_hex_color(value, &c)) {
                        m.bg = c;
                        m.hasBg = true;
                    }
                } else if (key == "bold") {
                    m.bold = value == "1" || value == "true";
                } else if (key == "align") {
                    m.align = grid_parse_align(value);
                } else if (key == "progress") {
                    char* endp = nullptr;
                    long p = std::strtol(value.c_str(), &endp, 10);
                    if (endp != value.c_str())
                        m.progress = (int32_t)std::clamp<long>(p, 0, 1000);
                } else if (key == "disabled") {
                    m.disabled = value == "1" || value == "true";
                } else if (key == "rowheight") {
                    char* endp = nullptr;
                    long h = std::strtol(value.c_str(), &endp, 10);
                    if (endp != value.c_str() && h > 0)
                        m.rowheight = (int32_t)std::min<long>(h, 100000);
                }
            }
        }
        if (semi == std::string::npos)
            break;
        pos = semi + 1;
    }
    return m;
}

static std::vector<int32_t> grid_share_widths(const std::vector<int32_t>& weights,
    int32_t usable)
{
    std::vector<int32_t> out;
    if (weights.empty() || usable <= 0)
        return out;
    std::vector<int64_t> shares;
    shares.reserve(weights.size());
    int64_t total = 0;
    for (int32_t w : weights) {
        int64_t s = std::max(0, w);
        shares.push_back(s);
        total += s;
    }
    if (total == 0) {
        shares.assign(weights.size(), 1);
        total = (int64_t)weights.size();
    }
    int64_t assigned = 0;
    for (size_t i = 0; i < shares.size(); ++i) {
        int32_t w = (int32_t)(shares[i] * (int64_t)usable / total);
        out.push_back(w);
        assigned += w;
    }
    int last = (int)shares.size() - 1;
    while (last > 0 && shares[last] == 0)
        --last;
    out[last] += usable - (int32_t)assigned;
    return out;
}

static std::vector<int32_t> grid_fit_columns(const std::vector<RsfGridColumn>& specs,
    int32_t usable)
{
    std::vector<int32_t> widths(specs.size(), 0);
    if (specs.empty() || usable <= 0)
        return widths;
    std::vector<int32_t> mins(specs.size(), 12);
    BFont font(*be_plain_font);
    for (size_t i = 0; i < specs.size(); ++i) {
        if (!grid_trim(specs[i].title).empty()) {
            float w = font.StringWidth(specs[i].title.c_str());
            mins[i] = std::max(28, (int32_t)std::ceil(w) + 18);
        }
    }
    bool hasFixed = false;
    for (const auto& s : specs) {
        if (s.width > 0) {
            hasFixed = true;
            break;
        }
    }
    if (!hasFixed) {
        int32_t totalMin = 0;
        for (int32_t m : mins)
            totalMin += m;
        if (usable <= totalMin) {
            for (size_t i = 0; i < specs.size(); ++i)
                widths[i] = std::max(1, mins[i]);
            return widths;
        }
        std::vector<int32_t> weights;
        weights.reserve(specs.size());
        for (const auto& s : specs)
            weights.push_back(std::max(0, s.weight));
        std::vector<int32_t> shares = grid_share_widths(weights, usable - totalMin);
        for (size_t i = 0; i < specs.size(); ++i)
            widths[i] = std::max(1, mins[i] + (i < shares.size() ? shares[i] : 0));
        return widths;
    }
    int32_t fixedTotal = 0;
    std::vector<size_t> flexible;
    for (size_t i = 0; i < specs.size(); ++i) {
        const auto& s = specs[i];
        if (s.width > 0) {
            widths[i] = std::max(s.width, mins[i]);
            fixedTotal += widths[i];
        } else {
            widths[i] = std::max(0, mins[i]);
            flexible.push_back(i);
        }
    }
    if (!flexible.empty()) {
        int32_t flexMin = 0;
        for (size_t i : flexible)
            flexMin += mins[i];
        int32_t remaining = usable - fixedTotal - flexMin;
        if (remaining > 0) {
            std::vector<int32_t> weights;
            weights.reserve(flexible.size());
            for (size_t i : flexible)
                weights.push_back(std::max(0, specs[i].weight));
            std::vector<int32_t> shares = grid_share_widths(weights, remaining);
            for (size_t k = 0; k < flexible.size(); ++k) {
                size_t i = flexible[k];
                widths[i] = std::max(1, mins[i] + (k < shares.size() ? shares[k] : 0));
            }
        } else {
            for (size_t i : flexible)
                widths[i] = std::max(100, mins[i]);
        }
    }
    int32_t total = 0;
    for (int32_t w : widths)
        total += w;
    if (total <= usable && !widths.empty()) {
        widths.back() += usable - total;
    }
    for (int32_t& w : widths)
        w = std::max(1, w);
    return widths;
}

static std::vector<std::string> grid_wrap_text(const BFont& font,
    const std::string& text, float maxWidth)
{
    std::vector<std::string> lines;
    if (text.empty()) {
        lines.push_back("");
        return lines;
    }
    float limit = std::max(8.0f, maxWidth);
    size_t start = 0;
    while (start <= text.size()) {
        size_t newline = text.find('\n', start);
        std::string paragraph = newline == std::string::npos
            ? text.substr(start) : text.substr(start, newline - start);
        if (paragraph.empty()) {
            lines.push_back("");
        } else if (font.StringWidth(paragraph.c_str()) <= limit) {
            lines.push_back(paragraph);
        } else {
            // Split by UTF-8 characters, preferring whitespace breaks.
            size_t pos = 0;
            while (pos < paragraph.size()) {
                size_t bestBreak = std::string::npos;
                size_t lastSpace = std::string::npos;
                size_t end = pos;
                while (end < paragraph.size()) {
                    size_t next = end + 1;
                    unsigned char c = (unsigned char)paragraph[end];
                    if ((c & 0x80) == 0) next = end + 1;
                    else if ((c & 0xe0) == 0xc0) next = end + 2;
                    else if ((c & 0xf0) == 0xe0) next = end + 3;
                    else if ((c & 0xf8) == 0xf0) next = end + 4;
                    next = std::min(next, paragraph.size());
                    std::string candidate = paragraph.substr(pos, next - pos);
                    if (font.StringWidth(candidate.c_str()) > limit && end > pos) {
                        bestBreak = lastSpace != std::string::npos && lastSpace > pos
                            ? lastSpace : end;
                        break;
                    }
                    if (c == ' ' || c == '\t')
                        lastSpace = next;
                    end = next;
                }
                if (end >= paragraph.size()) {
                    lines.push_back(grid_trim(paragraph.substr(pos)));
                    break;
                }
                if (bestBreak == std::string::npos)
                    bestBreak = end;
                std::string piece = paragraph.substr(pos, bestBreak - pos);
                lines.push_back(grid_trim(piece));
                pos = bestBreak;
                while (pos < paragraph.size()
                    && (paragraph[pos] == ' ' || paragraph[pos] == '\t'))
                    ++pos;
            }
        }
        if (newline == std::string::npos)
            break;
        start = newline + 1;
    }
    if (lines.empty())
        lines.push_back("");
    return lines;
}

static BBitmap* grid_lookup_icon(const std::string& name)
{
    // Replaced bitmaps are retired rather than freed so a table/tree draw
    // already holding a pointer can never observe a use-after-free.
    std::lock_guard<std::mutex> lock(g_grid_icons_mutex);
    auto it = g_grid_icons.find(name);
    if (it != g_grid_icons.end())
        return it->second;
    return nullptr;
}

static void grid_draw_progress(BView* view, BRect rect, int32_t progress,
    rgb_color fg, rgb_color bg, rgb_color border, float alpha)
{
    BRect bar = rect;
    if (bar.Width() < 6.0f || bar.Height() < 4.0f)
        return;
    view->SetDrawingMode(B_OP_COPY);
    view->SetHighColor(bg);
    view->FillRect(bar);
    view->SetHighColor(border);
    view->SetPenSize(1.0f);
    view->StrokeRect(BRect(bar.left + 0.5f, bar.top + 0.5f,
        bar.right - 0.5f, bar.bottom - 0.5f));
    BRect inner = bar.InsetByCopy(2.0f, 2.0f);
    float fraction = std::clamp((float)progress / 1000.0f, 0.0f, 1.0f);
    if (inner.Width() > 0.0f && inner.Height() > 0.0f) {
        BRect fillRect(inner.left, inner.top,
            inner.left + inner.Width() * fraction, inner.bottom);
        rgb_color fill = fg;
        fill.alpha = (uint8_t)std::lround(255.0f * alpha);
        view->SetHighColor(fill);
        view->FillRect(fillRect);
    }
    BFont font(*be_plain_font);
    view->SetFont(&font);
    font_height fh{};
    font.GetHeight(&fh);
    std::string label = std::to_string(std::clamp(progress / 10, 0, 100)) + "%";
    float tw = font.StringWidth(label.c_str());
    float x = std::max(bar.left + 2.0f, (bar.left + bar.right - tw) / 2.0f);
    float baseline = std::round((bar.top + bar.bottom + fh.ascent - fh.descent) / 2.0f);
    rgb_color textColor = grid_contrast_text(bg);
    textColor.alpha = (uint8_t)std::lround(255.0f * alpha);
    view->SetHighColor(textColor);
    view->DrawString(label.c_str(), BPoint(x, baseline));
}

static void grid_draw_cell(BView* view, BRect cell, const RsfGridCellMarkup& markup,
    const RsfGridColumn* column, bool selected, rgb_color selectionBg,
    rgb_color selectionFg, rgb_color tableBg, rgb_color tableFg,
    bool wordWrap, bool enabled, bool showGrid, rgb_color gridColor,
    int32_t firstColIndent = 0)
{
    if (cell.Width() <= 0.0f || cell.Height() <= 0.0f)
        return;
    view->PushState();
    view->ClipToRect(cell);
    view->SetDrawingMode(B_OP_COPY);
    rgb_color bg = tableBg;
    if (selected)
        bg = selectionBg;
    else if (markup.hasBg)
        bg = markup.bg;
    if (bg.alpha == 0)
        bg.alpha = 255;
    if (markup.hasBg && !selected) {
        view->SetHighColor(bg);
        view->FillRect(cell);
    }
    float alpha = (enabled && !markup.disabled) ? 1.0f : 0.45f;

    // Progress markup paints a native-looking progress bar instead of text.
    if (markup.progress >= 0) {
        BRect bar(cell.left + 3.0f, cell.top + 2.0f,
            cell.right - 3.0f, cell.bottom - 2.0f);
        grid_draw_progress(view, bar, markup.progress,
            selected ? selectionBg : highlight_color(),
            selected ? grid_blend(selectionFg, selectionBg, 0.25f) : control_bg(),
            control_border(), alpha);
        view->PopState();
        return;
    }

    float left = cell.left + 4.0f + (float)firstColIndent;
    float right = cell.right - 4.0f;
    if (right <= left) {
        view->PopState();
        return;
    }

    rgb_color fg;
    if (selected) {
        fg = selectionFg;
    } else if (markup.hasFg) {
        fg = markup.fg;
    } else if (markup.hasBg) {
        fg = grid_contrast(markup.bg);
    } else {
        fg = tableFg;
    }
    if (alpha < 1.0f)
        fg = grid_blend(fg, bg, alpha);
    fg.alpha = 255;

    if (!markup.icon.empty()) {
        BBitmap* icon = grid_lookup_icon(markup.icon);
        if (icon != nullptr && icon->IsValid()) {
            float size = 16.0f;
            float iy = std::round((cell.top + cell.bottom - size) / 2.0f);
            view->SetDrawingMode(B_OP_ALPHA);
            view->SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
            view->DrawBitmap(icon, icon->Bounds(),
                BRect(left, iy, left + size - 1.0f, iy + size - 1.0f));
            view->SetDrawingMode(B_OP_COPY);
            left += size + 4.0f;
            if (right <= left) {
                view->PopState();
                return;
            }
        }
    }

    BFont font(*be_plain_font);
    if (markup.bold)
        font.SetFace(B_BOLD_FACE);
    view->SetFont(&font);
    font_height fh{};
    font.GetHeight(&fh);
    float lineHeight = std::ceil(fh.ascent + fh.descent + fh.leading);
    if (lineHeight <= 0.0f)
        lineHeight = 16.0f;
    int32_t align = markup.align >= 0 ? markup.align
        : (column != nullptr ? column->align : 0);
    view->SetHighColor(fg);
    std::vector<std::string> lines;
    if (wordWrap && font.StringWidth(markup.text.c_str()) > (right - left))
        lines = grid_wrap_text(font, markup.text, right - left);
    else
        lines.push_back(markup.text);
    if (lines.size() == 1) {
        const std::string& line = lines[0];
        float tw = font.StringWidth(line.c_str());
        float x = left;
        if (align == 1)
            x = std::max(left, right - tw);
        else if (align == 2)
            x = std::max(left, (left + right - tw) / 2.0f);
        float baseline = std::round((cell.top + cell.bottom + fh.ascent - fh.descent) / 2.0f);
        view->DrawString(line.c_str(), BPoint(x, baseline));
    } else {
        float totalH = lineHeight * (float)lines.size();
        float y = cell.top + std::max(2.0f, (cell.Height() - totalH) / 2.0f);
        for (const std::string& line : lines) {
            float tw = font.StringWidth(line.c_str());
            float x = left;
            if (align == 1)
                x = std::max(left, right - tw);
            else if (align == 2)
                x = std::max(left, (left + right - tw) / 2.0f);
            float baseline = y + fh.ascent;
            view->DrawString(line.c_str(), BPoint(x, baseline));
            y += lineHeight;
        }
    }
    (void)showGrid;
    (void)gridColor;
    view->PopState();
}

static void grid_draw_vertical_grid(BView* view, BRect body, float x,
    float top, float bottom, rgb_color color)
{
    if (x < body.left || x > body.right)
        return;
    view->SetHighColor(color);
    view->SetPenSize(1.0f);
    view->StrokeLine(BPoint(std::floor(x) + 0.5f, top),
        BPoint(std::floor(x) + 0.5f, bottom));
}

// Forward declaration for the table.
class RsfTableCellHost;

class RsfGridScrollBar : public BView {
public:
    RsfGridScrollBar(RsfTableView* owner, bool vertical);
    RsfGridScrollBar(RsfTreeView* owner, bool vertical);
    void Update(int32_t value, int32_t maxValue, int32_t page);
    void Draw(BRect updateRect) override;
    void MouseDown(BPoint where) override;
    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override;
    void MouseUp(BPoint where) override;
    void FrameResized(float width, float height) override;

    RsfTableView* fOwner = nullptr;
    RsfTreeView* fTreeOwner = nullptr;
    bool fVertical;
    int32_t fValue = 0;
    int32_t fMax = 0;
    int32_t fPage = 0;
    bool fDragging = false;
    float fDragOffset = 0.0f;

    float Length() const;
    float ThumbLength() const;
    float ThumbStart() const;
    BRect ThumbRect() const;
};

class RsfTreeView;

class RsfTableView : public BView {
public:
    RsfTableView(BRect frame, uint64_t node, uint64_t window);
    ~RsfTableView() override;
    void AttachedToWindow() override;
    void FrameResized(float width, float height) override;
    void Draw(BRect updateRect) override;
    void MouseDown(BPoint where) override;
    void MouseUp(BPoint where) override;
    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override;
    void KeyDown(const char* bytes, int32_t numBytes) override;
    void MessageReceived(BMessage* message) override;
    void GetPreferredSize(float* width, float* height) override;

    void SetColumns(const std::vector<RsfGridColumn>& columns);
    void SetRows(const std::vector<std::vector<std::string>>& rows);
    void SetFlags(bool header, bool grid, bool wrap, bool noSel,
        bool scrollbar, int32_t rowHeight);
    void SetSelection(const std::vector<int32_t>& rows);
    void GetSelection(std::vector<int32_t>& out) const;
    void ApplyColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg);
    void AttachCell(uint64_t child, BView* view, int32_t kind, int32_t row,
        int32_t col);
    void DetachCell(uint64_t child);
    void DetachAllCells(BView* fallbackParent);
    bool HasCell(uint64_t child) const;
    void UpdateCells();
    void SetCellVisible(uint64_t child, bool visible);
    void HandleCellMouseDown(BView* source, BPoint where);
    bool HandleCellWheel(const BMessage* message);
    void HandleClickAt(BPoint where, bool fromCell, int32_t clicksOverride);
    void ScrollToPos(int32_t x, int32_t y);
    int32_t ScrollValue(bool vertical) const;
    int32_t ScrollMaxValue(bool vertical) const;
    int32_t ScrollPage(bool vertical) const;
    void SetScrollFromBar(bool vertical, int32_t value);

    uint64_t fNode;
    uint64_t fWindow;
    std::vector<RsfGridColumn> fColumns;
    struct Row {
        std::vector<std::string> raw;
        std::vector<RsfGridCellMarkup> cells;
        bool widgetBacked = false;
        int32_t explicitHeight = 0;
    };
    std::vector<Row> fRows;
    std::vector<int32_t> fWidths;
    std::vector<int32_t> fColLeft;
    std::vector<int32_t> fRowTops;
    std::vector<int32_t> fRowHeights;
    std::vector<int32_t> fSelected;
    int32_t fCursorRow = -1;
    int32_t fScrollX = 0;
    int32_t fScrollY = 0;
    int32_t fContentW = 0;
    int32_t fContentH = 0;
    int32_t fHeaderHeight = 24;
    int32_t fDefaultRowHeight = 24;
    bool fHasHeader = true;
    bool fShowGrid = true;
    bool fWordWrap = true;
    bool fNoSelection = false;
    bool fShowScrollbar = true;
    bool fVBar = false;
    bool fHBar = false;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};
    BRect fBodyRect = BRect(0, 0, 1, 1);
    int32_t fViewportW = 0;
    int32_t fViewportH = 0;
    double fLastClickTime = -1.0;
    int32_t fLastClickRow = -1;

    struct CellEntry {
        uint64_t node = 0;
        BView* view = nullptr;
        int32_t kind = 0;
        int32_t row = 0;
        int32_t column = 0;
        bool propVisible = true;
    };
    std::unordered_map<uint64_t, CellEntry> fCells;
    RsfTableCellHost* fCellHost = nullptr;
    RsfGridScrollBar* fVScroll = nullptr;
    RsfGridScrollBar* fHScroll = nullptr;

    void ComputeLayout();
    void UpdateRowHeights();
    int32_t RowAtY(float y) const;
    int32_t ColumnAtX(float x) const;
    bool IsSelected(int32_t row) const;
    void Enqueue(int32_t kind, int64_t ival = 0, int32_t x = 0, int32_t y = 0);
    void EnsureCursorVisible();
    double NowSeconds() const;
};

class RsfTableCellHost : public BView {
public:
    explicit RsfTableCellHost(RsfTableView* owner);
    void Draw(BRect updateRect) override;
    void MouseDown(BPoint where) override;
    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override;
    void MessageReceived(BMessage* message) override;
    BPoint ToTable(BPoint where) const;
    RsfTableView* fOwner;
};

class RsfTreeView : public BView {
public:
    RsfTreeView(BRect frame, uint64_t node, uint64_t window);
    ~RsfTreeView() override {}
    void FrameResized(float width, float height) override;
    void Draw(BRect updateRect) override;
    void MouseDown(BPoint where) override;
    void KeyDown(const char* bytes, int32_t numBytes) override;
    void MessageReceived(BMessage* message) override;
    void GetPreferredSize(float* width, float* height) override;

    void SetColumns(const std::vector<RsfGridColumn>& columns);
    void SetRows(const std::vector<std::vector<std::string>>& rows);
    void SetFlags(bool header, bool grid, bool wrap, bool noSel,
        bool scrollbar, int32_t rowHeight);
    void SetSelection(const std::vector<int32_t>& rows);
    void GetSelection(std::vector<int32_t>& out) const;
    void ApplyColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg);
    void ScrollToPos(int32_t x, int32_t y);
    int32_t ScrollValue(bool vertical) const;
    int32_t ScrollMaxValue(bool vertical) const;
    int32_t ScrollPage(bool vertical) const;
    void SetScrollFromBar(bool vertical, int32_t value);

    struct Node {
        int32_t depth = 0;
        int32_t top = 0;
        int32_t parent = -1;
        std::vector<int32_t> children;
        bool expanded = true;
        std::vector<RsfGridCellMarkup> cells;
        int32_t explicitHeight = 0;
    };
    uint64_t fNode;
    uint64_t fWindow;
    std::vector<RsfGridColumn> fColumns;
    std::vector<Node> fNodes;
    std::vector<int32_t> fRoots;
    std::vector<int32_t> fVisible;
    std::vector<int32_t> fSelectedTops;
    int32_t fCursorTop = -1;
    std::vector<int32_t> fWidths;
    std::vector<int32_t> fColLeft;
    std::vector<int32_t> fVisibleTops;
    std::vector<int32_t> fRowHeights;
    int32_t fScrollX = 0;
    int32_t fScrollY = 0;
    int32_t fContentW = 0;
    int32_t fContentH = 0;
    int32_t fHeaderHeight = 24;
    int32_t fDefaultRowHeight = 24;
    bool fHasHeader = true;
    bool fShowGrid = true;
    bool fWordWrap = true;
    bool fNoSelection = false;
    bool fShowScrollbar = true;
    bool fVBar = false;
    bool fHBar = false;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};
    BRect fBodyRect = BRect(0, 0, 1, 1);
    int32_t fViewportW = 0;
    int32_t fViewportH = 0;
    double fLastClickTime = -1.0;
    int32_t fLastClickRow = -1;
    RsfGridScrollBar* fVScroll = nullptr;
    RsfGridScrollBar* fHScroll = nullptr;

    void RebuildVisible();
    void ComputeLayout();
    void UpdateRowHeights();
    int32_t VisibleIndexAtY(float y) const;
    int32_t VisibleIndexForNode(int32_t nodeIndex) const;
    bool IsTopSelected(int32_t top) const;
    void Enqueue(int32_t kind, int64_t ival = 0, int32_t x = 0, int32_t y = 0);
    void EnsureTopVisible(int32_t top);
    double NowSeconds() const;
};

// --- scroll bar implementation ------------------------------------------------

RsfGridScrollBar::RsfGridScrollBar(RsfTableView* owner, bool vertical)
    : BView(BRect(0, 0, 1, 1), vertical ? "rsfusion-vbar" : "rsfusion-hbar",
          B_FOLLOW_NONE, B_WILL_DRAW | B_FRAME_EVENTS),
      fOwner(owner), fTreeOwner(nullptr), fVertical(vertical)
{
    SetViewColor(panel_bg());
    SetLowColor(panel_bg());
}

RsfGridScrollBar::RsfGridScrollBar(RsfTreeView* owner, bool vertical)
    : BView(BRect(0, 0, 1, 1), vertical ? "rsfusion-vbar" : "rsfusion-hbar",
          B_FOLLOW_NONE, B_WILL_DRAW | B_FRAME_EVENTS),
      fOwner(nullptr), fTreeOwner(owner), fVertical(vertical)
{
    SetViewColor(panel_bg());
    SetLowColor(panel_bg());
}

static void grid_scroll_owner_set(RsfTableView* table, RsfTreeView* tree,
    bool vertical, int32_t value)
{
    if (table != nullptr)
        table->SetScrollFromBar(vertical, value);
    else if (tree != nullptr)
        tree->SetScrollFromBar(vertical, value);
}

static int32_t grid_scroll_owner_parse(RsfTableView* table, RsfTreeView* tree,
    const BMessage* message, bool& handled)
{
    handled = false;
    if (message == nullptr || message->what != B_MOUSE_WHEEL_CHANGED)
        return 0;
    float dx = 0.0f, dy = 0.0f;
    if (message->FindFloat("be:wheel_delta_x", &dx) != B_OK)
        message->FindFloat("wheel_delta_x", &dx);
    if (message->FindFloat("be:wheel_delta_y", &dy) != B_OK)
        message->FindFloat("wheel_delta_y", &dy);
    handled = true;
    int32_t step = 28;
    int32_t px = (int32_t)std::lround(dx * (float)step);
    int32_t py = (int32_t)std::lround(dy * (float)step);
    int32_t curX = table != nullptr ? table->ScrollValue(false)
        : tree->ScrollValue(false);
    int32_t curY = table != nullptr ? table->ScrollValue(true)
        : tree->ScrollValue(true);
    int32_t nextX = std::max(0, curX - px);
    int32_t nextY = std::max(0, curY - py);
    if (table != nullptr)
        table->ScrollToPos(nextX, nextY);
    else
        tree->ScrollToPos(nextX, nextY);
    return 1;
}

void RsfGridScrollBar::Update(int32_t value, int32_t maxValue, int32_t page)
{
    value = std::max(0, value);
    maxValue = std::max(0, maxValue);
    page = std::max(0, page);
    if (fValue == value && fMax == maxValue && fPage == page)
        return;
    fValue = value;
    fMax = maxValue;
    fPage = page;
    Invalidate();
}

float RsfGridScrollBar::Length() const
{
    BRect b = Bounds();
    return std::max(1.0f, fVertical ? b.Height() : b.Width());
}

float RsfGridScrollBar::ThumbLength() const
{
    float track = Length();
    float total = (float)(fMax + std::max(1, fPage));
    float fraction = total > 0.0f ? (float)std::max(1, fPage) / total : 1.0f;
    return std::clamp(track * fraction, 12.0f, track);
}

float RsfGridScrollBar::ThumbStart() const
{
    float track = Length();
    float thumb = ThumbLength();
    float travel = std::max(0.0f, track - thumb);
    float fraction = fMax > 0 ? (float)std::clamp(fValue, 0, fMax) / (float)fMax : 0.0f;
    return travel * fraction;
}

BRect RsfGridScrollBar::ThumbRect() const
{
    BRect b = Bounds();
    float start = ThumbStart();
    float len = ThumbLength();
    if (fVertical)
        return BRect(b.left, b.top + start, b.right, b.top + start + len - 1.0f);
    return BRect(b.left + start, b.top, b.left + start + len - 1.0f, b.bottom);
}

void RsfGridScrollBar::Draw(BRect updateRect)
{
    SetDrawingMode(B_OP_COPY);
    BRect bounds = Bounds();
    rgb_color base = panel_bg();
    orientation orient = fVertical ? B_VERTICAL : B_HORIZONTAL;
    be_control_look->DrawScrollBarBackground(this, bounds, updateRect, base, 0,
        orient);
    BRect thumb = ThumbRect();
    BRect t = thumb;
    be_control_look->DrawScrollBarThumb(this, t, updateRect, base,
        fDragging ? BControlLook::B_ACTIVATED : 0, orient);
    be_control_look->DrawScrollBarBorder(this, bounds, updateRect, base, 0,
        orient);
}

void RsfGridScrollBar::MouseDown(BPoint where)
{
    MakeFocus(true);
    BRect thumb = ThumbRect();
    float pos = fVertical ? where.y : where.x;
    float tstart = fVertical ? thumb.top : thumb.left;
    float tend = fVertical ? thumb.bottom : thumb.right;
    if (pos >= tstart && pos <= tend) {
        fDragging = true;
        fDragOffset = pos - tstart;
    } else {
        float track = Length();
        float thumbLen = ThumbLength();
        float travel = std::max(1.0f, track - thumbLen);
        float targetStart = std::clamp(pos - thumbLen * 0.5f, 0.0f, travel);
        int32_t target = fMax > 0
            ? (int32_t)std::lround(targetStart / travel * (float)fMax) : 0;
        grid_scroll_owner_set(fOwner, fTreeOwner, fVertical, target);
        fDragging = true;
        fDragOffset = thumbLen * 0.5f;
    }
}

void RsfGridScrollBar::MouseMoved(BPoint where, uint32_t transit,
    const BMessage* drag)
{
    (void)transit;
    (void)drag;
    if (!fDragging || (fOwner == nullptr && fTreeOwner == nullptr))
        return;
    float track = Length();
    float thumbLen = ThumbLength();
    float travel = std::max(1.0f, track - thumbLen);
    float pos = (fVertical ? where.y : where.x) - fDragOffset;
    float fraction = std::clamp(pos / travel, 0.0f, 1.0f);
    int32_t target = (int32_t)std::lround(fraction * (float)fMax);
    grid_scroll_owner_set(fOwner, fTreeOwner, fVertical, target);
}

void RsfGridScrollBar::MouseUp(BPoint where)
{
    (void)where;
    fDragging = false;
    Invalidate();
}

void RsfGridScrollBar::FrameResized(float width, float height)
{
    (void)width;
    (void)height;
    Invalidate();
}

// --- table cell host ---------------------------------------------------------

RsfTableCellHost::RsfTableCellHost(RsfTableView* owner)
    : BView(BRect(0, 0, 1, 1), "rsfusion-cellhost", B_FOLLOW_NONE,
          B_WILL_DRAW | B_FRAME_EVENTS | B_TRANSPARENT_BACKGROUND),
      fOwner(owner)
{
    SetViewColor(B_TRANSPARENT_COLOR);
    SetLowColor(B_TRANSPARENT_COLOR);
}

void RsfTableCellHost::Draw(BRect updateRect)
{
    (void)updateRect;
}

BPoint RsfTableCellHost::ToTable(BPoint where) const
{
    BRect f = Frame();
    return BPoint(where.x + f.left, where.y + f.top);
}

void RsfTableCellHost::MouseDown(BPoint where)
{
    if (fOwner != nullptr)
        fOwner->HandleClickAt(ToTable(where), true, -1);
}

void RsfTableCellHost::MouseMoved(BPoint where, uint32_t transit,
    const BMessage* drag)
{
    (void)where;
    (void)transit;
    (void)drag;
}

void RsfTableCellHost::MessageReceived(BMessage* message)
{
    if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
        && fOwner != nullptr && fOwner->HandleCellWheel(message))
        return;
    BView::MessageReceived(message);
}

// --- table implementation ----------------------------------------------------

RsfTableView::RsfTableView(BRect frame, uint64_t node, uint64_t window)
    : BView(frame, "rsfusion-table", B_FOLLOW_NONE,
          B_WILL_DRAW | B_FRAME_EVENTS | B_NAVIGABLE | B_FULL_UPDATE_ON_RESIZE),
      fNode(node), fWindow(window)
{
    SetViewColor(document_bg());
    SetLowColor(document_bg());
    SetHighColor(document_fg());
    fCellHost = new RsfTableCellHost(this);
    fCellHost->SetResizingMode(B_FOLLOW_NONE);
    AddChild(fCellHost);
    fVScroll = new RsfGridScrollBar(this, true);
    fVScroll->SetResizingMode(B_FOLLOW_NONE);
    AddChild(fVScroll);
    fHScroll = new RsfGridScrollBar(this, false);
    fHScroll->SetResizingMode(B_FOLLOW_NONE);
    AddChild(fHScroll);
    rsf_set_view_shown(fVScroll, false);
    rsf_set_view_shown(fHScroll, false);
}

RsfTableView::~RsfTableView()
{
}

void RsfTableView::AttachedToWindow()
{
    BView::AttachedToWindow();
    ComputeLayout();
}

void RsfTableView::FrameResized(float width, float height)
{
    (void)width;
    (void)height;
    ComputeLayout();
    Invalidate();
}

void RsfTableView::GetPreferredSize(float* width, float* height)
{
    if (width != nullptr)
        *width = 240.0f;
    if (height != nullptr)
        *height = 150.0f;
}

void RsfTableView::Enqueue(int32_t kind, int64_t ival, int32_t x, int32_t y)
{
    RsfHaikuEvent event{};
    event.kind = kind;
    event.node = fNode;
    event.window = fWindow;
    event.ival = ival;
    event.x = x;
    event.y = y;
    enqueue_event(event);
}

double RsfTableView::NowSeconds() const
{
    auto now = std::chrono::steady_clock::now().time_since_epoch();
    return std::chrono::duration<double>(now).count();
}

void RsfTableView::SetColumns(const std::vector<RsfGridColumn>& columns)
{
    fColumns = columns;
    if (fColumns.empty()) {
        // Derive a single fallback column per raw cell when no Header was
        // declared, so legacy Rows still render.
        size_t widest = 0;
        for (const auto& r : fRows)
            widest = std::max(widest, r.raw.size());
        for (size_t i = 0; i < widest; ++i)
            fColumns.push_back(RsfGridColumn{});
        if (fColumns.empty())
            fColumns.push_back(RsfGridColumn{});
    }
    ComputeLayout();
    Invalidate();
}

void RsfTableView::SetRows(const std::vector<std::vector<std::string>>& rows)
{
    std::vector<Row> next;
    next.reserve(rows.size());
    for (const auto& raw : rows) {
        Row row;
        row.raw = raw;
        row.widgetBacked = raw.empty();
        int32_t heightOverride = 0;
        for (const std::string& cell : raw) {
            RsfGridCellMarkup m = grid_parse_markup(cell);
            if (m.rowheight > 0)
                heightOverride = std::max(heightOverride, m.rowheight);
            row.cells.push_back(m);
        }
        row.explicitHeight = heightOverride;
        next.push_back(std::move(row));
    }
    fRows.swap(next);
    // Preserve selection and cursor across refills, dropping stale rows.
    std::vector<int32_t> selected;
    for (int32_t r : fSelected) {
        if (r >= 0 && (size_t)r < fRows.size())
            selected.push_back(r);
    }
    fSelected.swap(selected);
    if (fCursorRow >= (int32_t)fRows.size())
        fCursorRow = -1;
    if (fColumns.empty())
        SetColumns(fColumns);
    ComputeLayout();
    Invalidate();
}

void RsfTableView::SetFlags(bool header, bool grid, bool wrap, bool noSel,
    bool scrollbar, int32_t rowHeight)
{
    bool noSelBecameTrue = noSel && !fNoSelection;
    fHasHeader = header;
    fShowGrid = grid;
    fWordWrap = wrap;
    fNoSelection = noSel;
    fShowScrollbar = scrollbar;
    fDefaultRowHeight = std::max(1, rowHeight);
    if (noSelBecameTrue || noSel) {
        fSelected.clear();
        fCursorRow = -1;
    }
    ComputeLayout();
    Invalidate();
}

void RsfTableView::SetSelection(const std::vector<int32_t>& rows)
{
    fSelected.clear();
    if (!fNoSelection) {
        for (int32_t r : rows) {
            if (r >= 0 && (size_t)r < fRows.size()
                && std::find(fSelected.begin(), fSelected.end(), r) == fSelected.end())
                fSelected.push_back(r);
        }
        std::sort(fSelected.begin(), fSelected.end());
    }
    UpdateCells();
    Invalidate();
}

void RsfTableView::GetSelection(std::vector<int32_t>& out) const
{
    out.clear();
    if (fNoSelection)
        return;
    out = fSelected;
    std::sort(out.begin(), out.end());
    out.erase(std::unique(out.begin(), out.end()), out.end());
}

void RsfTableView::ApplyColors(bool hasFg, rgb_color fg, bool hasBg,
    rgb_color bg)
{
    fHasFg = hasFg;
    fFg = fg;
    fHasBg = hasBg;
    fBg = bg;
    rgb_color bgc = hasBg ? bg : grid_default_bg();
    SetViewColor(bgc);
    SetLowColor(bgc);
    SetHighColor(hasFg ? fg : grid_default_fg());
    UpdateCells();
    Invalidate();
}

bool RsfTableView::IsSelected(int32_t row) const
{
    if (fNoSelection)
        return false;
    return std::find(fSelected.begin(), fSelected.end(), row) != fSelected.end();
}

void RsfTableView::UpdateRowHeights()
{
    fRowHeights.assign(fRows.size(), fDefaultRowHeight);
    BFont font(*be_plain_font);
    font_height fh{};
    font.GetHeight(&fh);
    float lineHeight = std::ceil(fh.ascent + fh.descent + fh.leading);
    if (lineHeight <= 0.0f)
        lineHeight = 16.0f;
    for (size_t r = 0; r < fRows.size(); ++r) {
        int32_t h = fRows[r].explicitHeight > 0
            ? fRows[r].explicitHeight : fDefaultRowHeight;
        if (fWordWrap) {
            for (size_t c = 0; c < fRows[r].cells.size(); ++c) {
                const RsfGridCellMarkup& m = fRows[r].cells[c];
                if (m.progress >= 0)
                    continue;
                int32_t w = c < fWidths.size() ? fWidths[c] : 0;
                if (w <= 16)
                    continue;
                BFont cellFont(*be_plain_font);
                if (m.bold)
                    cellFont.SetFace(B_BOLD_FACE);
                float avail = (float)(w - (m.icon.empty() ? 8 : 28));
                if (avail < 8.0f)
                    avail = 8.0f;
                std::vector<std::string> lines = grid_wrap_text(cellFont, m.text, avail);
                int32_t needed = (int32_t)std::ceil(lineHeight * (float)lines.size()) + 6;
                h = std::max(h, needed);
            }
        }
        fRowHeights[r] = std::max(1, h);
    }
}

void RsfTableView::ComputeLayout()
{
    BRect bounds = Bounds();
    int32_t w = std::max(1, (int32_t)std::lround(bounds.Width()));
    int32_t h = std::max(1, (int32_t)std::lround(bounds.Height()));
    BFont plain(*be_plain_font);
    font_height fh{};
    plain.GetHeight(&fh);
    float fontH = std::ceil(fh.ascent + fh.descent + fh.leading);
    fHeaderHeight = fHasHeader ? std::max(24, (int32_t)fontH + 10) : 0;
    const int32_t barSize = 14;

    bool vbar = false;
    bool hbar = false;
    std::vector<int32_t> widths;
    for (int iter = 0; iter < 4; ++iter) {
        int32_t viewportW = std::max(1, w - (vbar ? barSize : 0));
        widths = grid_fit_columns(fColumns, viewportW);
        int32_t totalW = 0;
        for (int32_t cw : widths)
            totalW += cw;
        bool newHbar = totalW > viewportW;
        fWidths = widths;
        UpdateRowHeights();
        int32_t contentH = 0;
        for (int32_t rh : fRowHeights)
            contentH += rh;
        int32_t viewportH = std::max(1, h - fHeaderHeight - (newHbar ? barSize : 0));
        bool newVbar = fShowScrollbar && contentH > viewportH;
        if (newHbar == hbar && newVbar == vbar) {
            hbar = newHbar;
            vbar = newVbar;
            break;
        }
        hbar = newHbar;
        vbar = newVbar;
    }
    // Final widths for the settled vertical scrollbar state.
    fViewportW = std::max(1, w - (vbar ? barSize : 0));
    fWidths = grid_fit_columns(fColumns, fViewportW);
    fColLeft.assign(fColumns.size(), 0);
    int32_t totalW = 0;
    for (size_t i = 0; i < fWidths.size(); ++i) {
        fColLeft[i] = totalW;
        totalW += fWidths[i];
    }
    fContentW = totalW;
    UpdateRowHeights();
    fRowTops.assign(fRows.size(), 0);
    int32_t y = 0;
    for (size_t i = 0; i < fRows.size(); ++i) {
        fRowTops[i] = y;
        y += fRowHeights[i];
    }
    fContentH = y;
    // Re-evaluate horizontal scrollbar after word-wrap height changes if needed.
    bool hbarFinal = totalW > fViewportW;
    int32_t viewportH = std::max(1, h - fHeaderHeight - (hbarFinal ? barSize : 0));
    bool vbarFinal = fShowScrollbar && fContentH > viewportH;
    if (vbarFinal != vbar || hbarFinal != hbar) {
        vbar = vbarFinal;
        hbar = hbarFinal;
        fViewportW = std::max(1, w - (vbar ? barSize : 0));
        fWidths = grid_fit_columns(fColumns, fViewportW);
        fColLeft.assign(fColumns.size(), 0);
        totalW = 0;
        for (size_t i = 0; i < fWidths.size(); ++i) {
            fColLeft[i] = totalW;
            totalW += fWidths[i];
        }
        fContentW = totalW;
        UpdateRowHeights();
        fRowTops.assign(fRows.size(), 0);
        y = 0;
        for (size_t i = 0; i < fRows.size(); ++i) {
            fRowTops[i] = y;
            y += fRowHeights[i];
        }
        fContentH = y;
        hbar = totalW > fViewportW;
        viewportH = std::max(1, h - fHeaderHeight - (hbar ? barSize : 0));
        vbar = fShowScrollbar && fContentH > viewportH;
    }
    fVBar = vbar;
    fHBar = hbar;
    fViewportH = std::max(1, h - fHeaderHeight - (fHBar ? barSize : 0));
    int32_t maxScrollX = std::max(0, fContentW - fViewportW);
    int32_t maxScrollY = std::max(0, fContentH - fViewportH);
    fScrollX = std::clamp(fScrollX, 0, maxScrollX);
    fScrollY = std::clamp(fScrollY, 0, maxScrollY);

    fBodyRect = BRect(0, (float)fHeaderHeight,
        (float)(fViewportW > 0 ? fViewportW - 1 : 0),
        (float)(fHeaderHeight + fViewportH - 1));
    if (fCellHost != nullptr) {
        fCellHost->MoveTo(0.0f, (float)fHeaderHeight);
        fCellHost->ResizeTo((float)std::max(1, fViewportW),
            (float)std::max(1, fViewportH));
        rsf_set_view_shown(fCellHost, true);
    }
    if (fVScroll != nullptr) {
        if (fVBar) {
            fVScroll->MoveTo((float)(w - barSize), (float)fHeaderHeight);
            fVScroll->ResizeTo((float)barSize, (float)std::max(1, fViewportH));
            fVScroll->Update(fScrollY, maxScrollY, fViewportH);
            rsf_set_view_shown(fVScroll, true);
        } else {
            rsf_set_view_shown(fVScroll, false);
        }
    }
    if (fHScroll != nullptr) {
        if (fHBar) {
            fHScroll->MoveTo(0.0f, (float)(fHeaderHeight + fViewportH));
            fHScroll->ResizeTo((float)std::max(1, fViewportW), (float)barSize);
            fHScroll->Update(fScrollX, maxScrollX, fViewportW);
            rsf_set_view_shown(fHScroll, true);
        } else {
            rsf_set_view_shown(fHScroll, false);
        }
    }
    UpdateCells();
}

int32_t RsfTableView::RowAtY(float y) const
{
    if (y < (float)fHeaderHeight)
        return -1;
    float contentY = y - (float)fHeaderHeight + (float)fScrollY;
    if (contentY < 0.0f)
        return -1;
    for (size_t i = 0; i < fRowTops.size(); ++i) {
        float top = (float)fRowTops[i];
        float bottom = top + (float)fRowHeights[i];
        if (contentY >= top && contentY < bottom)
            return (int32_t)i;
    }
    return -1;
}

int32_t RsfTableView::ColumnAtX(float x) const
{
    float contentX = x + (float)fScrollX;
    for (size_t i = 0; i < fColLeft.size(); ++i) {
        float left = (float)fColLeft[i];
        float right = left + (float)fWidths[i];
        if (contentX >= left && contentX < right)
            return (int32_t)i;
    }
    return -1;
}

void RsfTableView::Draw(BRect updateRect)
{
    (void)updateRect;
    BRect bounds = Bounds();
    int32_t w = std::max(1, (int32_t)std::lround(bounds.Width()));
    int32_t h = std::max(1, (int32_t)std::lround(bounds.Height()));
    SetDrawingMode(B_OP_COPY);
    rgb_color bg = fHasBg ? fBg : grid_default_bg();
    rgb_color fg = fHasFg ? fFg
        : (fHasBg ? grid_contrast(bg) : grid_default_fg());
    bg.alpha = 255;
    fg.alpha = 255;
    SetHighColor(bg);
    FillRect(BRect(0, 0, (float)w, (float)h));
    rgb_color gridColor = control_border();
    gridColor.alpha = 190;
    rgb_color selBg = highlight_color();
    selBg.alpha = 255;
    rgb_color selFg = grid_contrast(selBg);
    rgb_color headerBg = panel_bg();
    headerBg.alpha = 255;

    if (fColumns.empty()) {
        if (fHasHeader) {
            BRect hdr(0, 0, (float)w, (float)(fHeaderHeight - 1));
            SetHighColor(headerBg);
            FillRect(hdr);
        }
        return;
    }

    // Header strip (sticky, horizontally scrolled, clipped to viewport).
    if (fHasHeader && fHeaderHeight > 0) {
        BRect hdr(0, 0, (float)(fViewportW - 1), (float)(fHeaderHeight - 1));
        PushState();
        ClipToRect(hdr);
        SetHighColor(headerBg);
        FillRect(hdr);
        BFont headerFont(*be_plain_font);
        headerFont.SetFace(B_BOLD_FACE);
        SetFont(&headerFont);
        font_height fh{};
        headerFont.GetHeight(&fh);
        for (size_t c = 0; c < fColumns.size(); ++c) {
            float left = (float)fColLeft[c] - (float)fScrollX;
            float right = left + (float)fWidths[c];
            if (right <= 0.0f || left >= (float)fViewportW)
                continue;
            BRect cell(left, 0, right - 1.0f, (float)(fHeaderHeight - 1));
            PushState();
            ClipToRect(cell);
            const std::string& title = fColumns[c].title;
            float tw = headerFont.StringWidth(title.c_str());
            float available = cell.Width() - 12.0f;
            (void)tw;
            float x = cell.left + 6.0f;
            int32_t align = fColumns[c].align;
            if (align == 1)
                x = std::max(cell.left + 6.0f, cell.right - 6.0f - tw);
            else if (align == 2)
                x = std::max(cell.left + 6.0f,
                    (cell.left + cell.right - tw) / 2.0f);
            float baseline = std::round((cell.top + cell.bottom
                + fh.ascent - fh.descent) / 2.0f);
            SetHighColor(fg);
            DrawString(title.c_str(), BPoint(x, baseline));
            PopState();
            if (fShowGrid && c > 0) {
                grid_draw_vertical_grid(this, hdr, left, 3.0f,
                    (float)(fHeaderHeight - 4), gridColor);
            }
        }
        PopState();
        SetHighColor(gridColor);
        SetPenSize(1.0f);
        StrokeLine(BPoint(0, (float)fHeaderHeight - 0.5f),
            BPoint((float)(fViewportW - 1), (float)fHeaderHeight - 0.5f));
    }

    // Body rows, clipped to the viewport.
    BRect body(0, (float)fHeaderHeight,
        (float)(fViewportW - 1), (float)(fHeaderHeight + fViewportH - 1));
    PushState();
    ClipToRect(body);
    SetHighColor(bg);
    FillRect(body);
    for (size_t r = 0; r < fRows.size(); ++r) {
        float top = (float)fHeaderHeight + (float)fRowTops[r] - (float)fScrollY;
        float height = (float)fRowHeights[r];
        if (top + height <= (float)fHeaderHeight || top >= (float)(fHeaderHeight + fViewportH))
            continue;
        bool selected = IsSelected((int32_t)r);
        BRect rowRect(0, top, (float)(fViewportW - 1), top + height - 1.0f);
        if (selected) {
            SetHighColor(selBg);
            FillRect(rowRect);
        }
        for (size_t c = 0; c < fColumns.size(); ++c) {
            float left = (float)fColLeft[c] - (float)fScrollX;
            float cw = (float)fWidths[c];
            if (left + cw <= 0.0f || left >= (float)fViewportW)
                continue;
            BRect cell(left, top, left + cw - 1.0f, top + height - 1.0f);
            RsfGridCellMarkup empty;
            const RsfGridCellMarkup& markup = c < fRows[r].cells.size()
                ? fRows[r].cells[c] : empty;
            grid_draw_cell(this, cell, markup, &fColumns[c], selected, selBg,
                selFg, bg, fg, fWordWrap, true, fShowGrid, gridColor);
            if (fShowGrid && c > 0) {
                grid_draw_vertical_grid(this, body, left, top, top + height,
                    gridColor);
            }
        }
        if (fShowGrid) {
            SetHighColor(gridColor);
            SetPenSize(1.0f);
            StrokeLine(BPoint(0, std::floor(top + height) - 0.5f),
                BPoint((float)(fViewportW - 1), std::floor(top + height) - 0.5f));
        }
    }
    if (fCursorRow >= 0 && (size_t)fCursorRow < fRows.size() && !fNoSelection) {
        float top = (float)fHeaderHeight + (float)fRowTops[fCursorRow]
            - (float)fScrollY;
        BRect focus(0.5f, top + 0.5f, (float)(fViewportW - 1.5f),
            top + (float)fRowHeights[fCursorRow] - 1.5f);
        SetHighColor(highlight_color());
        SetPenSize(1.0f);
        if (IsFocus())
            StrokeRect(focus);
    }
    PopState();

    // Fill the small corner between both scrollbars.
    if (fVBar && fHBar) {
        BRect corner((float)(w - 14), (float)(fHeaderHeight + fViewportH),
            (float)(w - 1), (float)(h - 1));
        SetHighColor(panel_bg());
        FillRect(corner);
    }
}

void RsfTableView::ScrollToPos(int32_t x, int32_t y)
{
    int32_t maxX = std::max(0, fContentW - fViewportW);
    int32_t maxY = std::max(0, fContentH - fViewportH);
    x = std::clamp(x, 0, maxX);
    y = std::clamp(y, 0, maxY);
    if (x == fScrollX && y == fScrollY) {
        UpdateCells();
        return;
    }
    fScrollX = x;
    fScrollY = y;
    if (fVScroll != nullptr && fVBar)
        fVScroll->Update(fScrollY, maxY, fViewportH);
    if (fHScroll != nullptr && fHBar)
        fHScroll->Update(fScrollX, maxX, fViewportW);
    UpdateCells();
    Invalidate();
}

int32_t RsfTableView::ScrollValue(bool vertical) const
{
    return vertical ? fScrollY : fScrollX;
}

int32_t RsfTableView::ScrollMaxValue(bool vertical) const
{
    if (vertical)
        return std::max(0, fContentH - fViewportH);
    return std::max(0, fContentW - fViewportW);
}

int32_t RsfTableView::ScrollPage(bool vertical) const
{
    return vertical ? fViewportH : fViewportW;
}

void RsfTableView::SetScrollFromBar(bool vertical, int32_t value)
{
    if (vertical)
        ScrollToPos(fScrollX, value);
    else
        ScrollToPos(value, fScrollY);
}

void RsfTableView::AttachCell(uint64_t child, BView* view, int32_t kind,
    int32_t row, int32_t col)
{
    if (view == nullptr || fCellHost == nullptr)
        return;
    auto old = fCells.find(child);
    if (old != fCells.end() && old->second.view != nullptr
        && old->second.view != view
        && old->second.view->Parent() == fCellHost) {
        old->second.view->RemoveSelf();
    }
    CellEntry entry;
    entry.node = child;
    entry.view = view;
    entry.kind = kind;
    entry.row = row;
    entry.column = col;
    fCells[child] = entry;
    if (view->Parent() != fCellHost) {
        if (view->Parent() != nullptr)
            view->RemoveSelf();
        fCellHost->AddChild(view);
    }
    view->SetResizingMode(B_FOLLOW_NONE);
    UpdateCells();
}

void RsfTableView::DetachCell(uint64_t child)
{
    auto it = fCells.find(child);
    if (it == fCells.end())
        return;
    BView* view = it->second.view;
    fCells.erase(it);
    rgb_color selBg = highlight_color();
    rgb_color selFg = grid_contrast(selBg);
    selBg.alpha = 255;
    selFg.alpha = 255;
    rsf_apply_cell_selection_state(child, false, selFg, selBg);
    if (view != nullptr && fCellHost != nullptr && view->Parent() == fCellHost)
        view->RemoveSelf();
    UpdateCells();
}

void RsfTableView::DetachAllCells(BView* fallbackParent)
{
    for (auto& kv : fCells) {
        CellEntry& e = kv.second;
        rgb_color selBg = highlight_color();
        rgb_color selFg = grid_contrast(selBg);
        selBg.alpha = 255;
        selFg.alpha = 255;
        rsf_apply_cell_selection_state(e.node, false, selFg, selBg);
        if (e.view != nullptr && fCellHost != nullptr
            && e.view->Parent() == fCellHost) {
            e.view->RemoveSelf();
            if (fallbackParent != nullptr) {
                fallbackParent->AddChild(e.view);
                rsf_set_view_shown(e.view, false);
            }
        }
    }
    fCells.clear();
}

bool RsfTableView::HasCell(uint64_t child) const
{
    return fCells.find(child) != fCells.end();
}

void RsfTableView::UpdateCells()
{
    if (fCellHost == nullptr)
        return;
    rgb_color selBg = highlight_color();
    rgb_color selFg = grid_contrast(selBg);
    selBg.alpha = 255;
    selFg.alpha = 255;
    for (auto& kv : fCells) {
        CellEntry& e = kv.second;
        BView* view = e.view;
        if (view == nullptr)
            continue;
        bool valid = e.row >= 0 && (size_t)e.row < fRows.size()
            && e.column >= 0 && (size_t)e.column < fColumns.size()
            && e.column < (int32_t)fWidths.size()
            && e.row < (int32_t)fRowTops.size();
        bool shown = false;
        if (valid) {
            int32_t cw = fWidths[e.column];
            int32_t x = fColLeft[e.column] - fScrollX;
            int32_t y = fRowTops[e.row] - fScrollY;
            int32_t h = fRowHeights[e.row];
            int32_t pad = (e.kind == RSF_WK_TEXT || e.kind == RSF_WK_IMAGE
                || e.kind == RSF_WK_HYPERLINK) ? 4 : 0;
            int32_t px = x + pad;
            int32_t py = y + pad;
            int32_t pw = std::max(1, cw - 2 * pad);
            int32_t ph = std::max(1, h - 2 * pad);
            bool intersects = px + pw > 0 && px < fViewportW
                && py + ph > 0 && py < fViewportH;
            bool propVisible = rsf_widget_visible_for_cell(e.node);
            if (intersects && propVisible) {
                BRect f = view->Frame();
                if ((int32_t)std::lround(f.left) != px
                    || (int32_t)std::lround(f.top) != py
                    || (int32_t)std::lround(f.Width()) != pw
                    || (int32_t)std::lround(f.Height()) != ph) {
                    view->MoveTo((float)px, (float)py);
                    view->ResizeTo((float)pw, (float)ph);
                }
                bool selected = IsSelected(e.row) && !fNoSelection;
                rsf_apply_cell_selection_state(e.node, selected, selFg, selBg);
                shown = true;
            }
        }
        rsf_set_view_shown(view, shown);
    }
}

void RsfTableView::SetCellVisible(uint64_t child, bool visible)
{
    auto it = fCells.find(child);
    if (it != fCells.end())
        it->second.propVisible = visible;
    UpdateCells();
}

bool RsfTableView::HandleCellWheel(const BMessage* message)
{
    bool handled = false;
    grid_scroll_owner_parse(this, nullptr, message, handled);
    return handled;
}

void RsfTableView::HandleCellMouseDown(BView* source, BPoint where)
{
    if (source == nullptr || fCellHost == nullptr)
        return;
    BPoint p = where;
    BView* v = source;
    while (v != nullptr && v != this) {
        BRect f = v->Frame();
        p.x += f.left;
        p.y += f.top;
        v = v->Parent();
    }
    HandleClickAt(p, true, -1);
}

void RsfTableView::HandleClickAt(BPoint where, bool fromCell,
    int32_t clicksOverride)
{
    (void)fromCell;
    MakeFocus(true);
    int32_t buttons = 0;
    const BMessage* msg = Window() != nullptr ? Window()->CurrentMessage()
        : nullptr;
    int32_t clicksOverrideValue = clicksOverride;
    if (msg != nullptr)
        msg->FindInt32("buttons", &buttons);
    if (msg != nullptr && clicksOverrideValue <= 0) {
        int32 found = 0;
        if (msg->FindInt32("clicks", &found) == B_OK && found > 0)
            clicksOverrideValue = found;
    }
    bool right = (buttons & B_SECONDARY_MOUSE_BUTTON) != 0;
    bool middle = (buttons & B_TERTIARY_MOUSE_BUTTON) != 0;
    (void)middle;
    float x = where.x;
    float y = where.y;
    if (fHasHeader && y < (float)fHeaderHeight) {
        if (!right) {
            int32_t col = ColumnAtX(x);
            if (col >= 0)
                Enqueue(RSF_EV_HEADER_CLICKED, col, (int32_t)std::lround(x),
                    (int32_t)std::lround(y));
        }
        return;
    }
    int32_t row = RowAtY(y);
    if (row < 0) {
        if (!right && !fNoSelection && !fSelected.empty()) {
            fSelected.clear();
            Enqueue(RSF_EV_SELECTION_CHANGED);
            UpdateCells();
            Invalidate();
        }
        fCursorRow = -1;
        fLastClickTime = -1.0;
        fLastClickRow = -1;
        return;
    }
    if (right) {
        Enqueue(RSF_EV_CONTEXT_REQUEST, row, (int32_t)std::lround(x),
            (int32_t)std::lround(y));
        return;
    }
    int32_t clicks = clicksOverrideValue;
    if (clicks <= 0) {
        double now = NowSeconds();
        if (fLastClickRow == row && fLastClickTime >= 0.0
            && now - fLastClickTime < 0.45) {
            clicks = 2;
            fLastClickTime = -1.0;
            fLastClickRow = -1;
        } else {
            clicks = 1;
            fLastClickTime = now;
            fLastClickRow = row;
        }
    }
    fCursorRow = row;
    if (!fNoSelection) {
        bool changed = !(fSelected.size() == 1 && fSelected[0] == row);
        fSelected.assign(1, row);
        if (changed)
            Enqueue(RSF_EV_SELECTION_CHANGED);
        UpdateCells();
        Invalidate();
    }
    if (clicks >= 2)
        Enqueue(RSF_EV_ROW_DOUBLE_CLICKED, row, (int32_t)std::lround(x),
            (int32_t)std::lround(y));
    else
        Enqueue(RSF_EV_ROW_CLICKED, row, (int32_t)std::lround(x),
            (int32_t)std::lround(y));
}

void RsfTableView::EnsureCursorVisible()
{
    if (fCursorRow < 0 || (size_t)fCursorRow >= fRowTops.size())
        return;
    int32_t top = fRowTops[fCursorRow];
    int32_t bottom = top + fRowHeights[fCursorRow];
    if (top < fScrollY)
        ScrollToPos(fScrollX, top);
    else if (bottom > fScrollY + fViewportH)
        ScrollToPos(fScrollX, bottom - fViewportH);
}

void RsfTableView::MouseDown(BPoint where)
{
    HandleClickAt(where, false, -1);
}

void RsfTableView::MouseUp(BPoint where)
{
    (void)where;
}

void RsfTableView::MouseMoved(BPoint where, uint32_t transit,
    const BMessage* drag)
{
    (void)where;
    (void)transit;
    (void)drag;
}

void RsfTableView::KeyDown(const char* bytes, int32_t numBytes)
{
    if (bytes == nullptr || numBytes <= 0 || fRows.empty()) {
        BView::KeyDown(bytes, numBytes);
        return;
    }
    uint8_t c = (uint8_t)bytes[0];
    int32_t count = (int32_t)fRows.size();
    int32_t cur = fCursorRow >= 0 ? fCursorRow : 0;
    int32_t next = cur;
    int32_t pageRows = std::max(1, fViewportH / std::max(1, fDefaultRowHeight));
    bool handled = true;
    if (c == B_UP_ARROW)
        next = cur - 1;
    else if (c == B_DOWN_ARROW)
        next = cur + 1;
    else if (c == B_HOME)
        next = 0;
    else if (c == B_END)
        next = count - 1;
    else if (c == B_PAGE_UP)
        next = cur - pageRows;
    else if (c == B_PAGE_DOWN)
        next = cur + pageRows;
    else
        handled = false;
    if (!handled) {
        if (c != B_TAB && c != B_RETURN)
            BView::KeyDown(bytes, numBytes);
        return;
    }
    next = std::clamp(next, 0, count - 1);
    fCursorRow = next;
    if (!fNoSelection) {
        bool changed = !(fSelected.size() == 1 && fSelected[0] == next);
        fSelected.assign(1, next);
        if (changed)
            Enqueue(RSF_EV_SELECTION_CHANGED);
        UpdateCells();
    }
    EnsureCursorVisible();
    Invalidate();
}

void RsfTableView::MessageReceived(BMessage* message)
{
    if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
        && HandleCellWheel(message))
        return;
    BView::MessageReceived(message);
}

// --- tree implementation -----------------------------------------------------

RsfTreeView::RsfTreeView(BRect frame, uint64_t node, uint64_t window)
    : BView(frame, "rsfusion-tree", B_FOLLOW_NONE,
          B_WILL_DRAW | B_FRAME_EVENTS | B_NAVIGABLE | B_FULL_UPDATE_ON_RESIZE),
      fNode(node), fWindow(window)
{
    SetViewColor(document_bg());
    SetLowColor(document_bg());
    SetHighColor(document_fg());
    fVScroll = new RsfGridScrollBar(this, true);
    fVScroll->SetResizingMode(B_FOLLOW_NONE);
    AddChild(fVScroll);
    fHScroll = new RsfGridScrollBar(this, false);
    fHScroll->SetResizingMode(B_FOLLOW_NONE);
    AddChild(fHScroll);
    rsf_set_view_shown(fVScroll, false);
    rsf_set_view_shown(fHScroll, false);
}

void RsfTreeView::GetPreferredSize(float* width, float* height)
{
    if (width != nullptr)
        *width = 240.0f;
    if (height != nullptr)
        *height = 150.0f;
}

void RsfTreeView::FrameResized(float width, float height)
{
    (void)width;
    (void)height;
    ComputeLayout();
    Invalidate();
}

void RsfTreeView::Enqueue(int32_t kind, int64_t ival, int32_t x, int32_t y)
{
    RsfHaikuEvent event{};
    event.kind = kind;
    event.node = fNode;
    event.window = fWindow;
    event.ival = ival;
    event.x = x;
    event.y = y;
    enqueue_event(event);
}

double RsfTreeView::NowSeconds() const
{
    auto now = std::chrono::steady_clock::now().time_since_epoch();
    return std::chrono::duration<double>(now).count();
}

void RsfTreeView::SetColumns(const std::vector<RsfGridColumn>& columns)
{
    fColumns = columns;
    if (fColumns.empty()) {
        size_t widest = 0;
        for (const Node& n : fNodes)
            widest = std::max(widest, n.cells.size());
        for (size_t i = 0; i < widest; ++i)
            fColumns.push_back(RsfGridColumn{});
        if (fColumns.empty())
            fColumns.push_back(RsfGridColumn{});
    }
    ComputeLayout();
    Invalidate();
}

void RsfTreeView::RebuildVisible()
{
    fVisible.clear();
    fVisibleTops.clear();
    std::function<void(int32_t)> walk = [&](int32_t index) {
        if (index < 0 || (size_t)index >= fNodes.size())
            return;
        fVisible.push_back(index);
        fVisibleTops.push_back(fNodes[index].top);
        if (fNodes[index].expanded) {
            for (int32_t child : fNodes[index].children)
                walk(child);
        }
    };
    for (int32_t root : fRoots)
        walk(root);
}

void RsfTreeView::SetRows(const std::vector<std::vector<std::string>>& rows)
{
    std::vector<Node> nodes;
    std::vector<int32_t> roots;
    std::vector<int32_t> stackNodes;
    std::vector<int32_t> tops;
    int32_t stackDepth = 0;
    int32_t nextTop = 0;
    for (const auto& raw : rows) {
        int32_t requested = 0;
        if (!raw.empty()) {
            std::string d = grid_trim(raw[0]);
            char* endp = nullptr;
            long parsed = std::strtol(d.c_str(), &endp, 10);
            if (endp != d.c_str() && parsed >= 0)
                requested = (int32_t)std::min<long>(parsed, 100000);
        }
        int32_t depth = std::min(requested, stackDepth);
        int32_t top = 0;
        if (depth == 0) {
            top = nextTop++;
        } else {
            int32_t parent = stackNodes[depth - 1];
            top = nodes[parent].top;
        }
        Node node;
        node.depth = depth;
        node.top = top;
        node.parent = depth > 0 ? stackNodes[depth - 1] : -1;
        if (depth == 0) {
            roots.push_back((int32_t)nodes.size());
        } else {
            int32_t parent = stackNodes[depth - 1];
            nodes[parent].children.push_back((int32_t)nodes.size());
        }
        int32_t explicitH = 0;
        for (size_t i = 1; i < raw.size(); ++i) {
            RsfGridCellMarkup m = grid_parse_markup(raw[i]);
            if (m.rowheight > 0)
                explicitH = std::max(explicitH, m.rowheight);
            node.cells.push_back(m);
        }
        node.explicitHeight = explicitH;
        int32_t index = (int32_t)nodes.size();
        nodes.push_back(std::move(node));
        stackNodes.resize(depth);
        stackNodes.push_back(index);
        tops.resize(depth);
        tops.push_back(top);
        stackDepth = depth + 1;
    }
    fNodes.swap(nodes);
    fRoots.swap(roots);
    fSelectedTops.erase(
        std::remove_if(fSelectedTops.begin(), fSelectedTops.end(),
            [&](int32_t t) { return t < 0 || (size_t)t >= fRoots.size(); }),
        fSelectedTops.end());
    std::sort(fSelectedTops.begin(), fSelectedTops.end());
    fSelectedTops.erase(std::unique(fSelectedTops.begin(), fSelectedTops.end()),
        fSelectedTops.end());
    if (fCursorTop < 0 || (size_t)fCursorTop >= fRoots.size())
        fCursorTop = -1;
    if (fColumns.empty())
        SetColumns(fColumns);
    RebuildVisible();
    ComputeLayout();
    Invalidate();
}

void RsfTreeView::SetFlags(bool header, bool grid, bool wrap, bool noSel,
    bool scrollbar, int32_t rowHeight)
{
    fHasHeader = header;
    fShowGrid = grid;
    fWordWrap = wrap;
    fNoSelection = noSel;
    fShowScrollbar = scrollbar;
    fDefaultRowHeight = std::max(1, rowHeight);
    if (noSel) {
        fSelectedTops.clear();
        fCursorTop = -1;
    }
    ComputeLayout();
    Invalidate();
}

void RsfTreeView::SetSelection(const std::vector<int32_t>& rows)
{
    fSelectedTops.clear();
    if (!fNoSelection) {
        for (int32_t t : rows) {
            if (t >= 0 && (size_t)t < fRoots.size())
                fSelectedTops.push_back(t);
        }
        std::sort(fSelectedTops.begin(), fSelectedTops.end());
        fSelectedTops.erase(std::unique(fSelectedTops.begin(),
            fSelectedTops.end()), fSelectedTops.end());
    }
    Invalidate();
}

void RsfTreeView::GetSelection(std::vector<int32_t>& out) const
{
    out.clear();
    if (fNoSelection)
        return;
    out = fSelectedTops;
    std::sort(out.begin(), out.end());
    out.erase(std::unique(out.begin(), out.end()), out.end());
}

void RsfTreeView::ApplyColors(bool hasFg, rgb_color fg, bool hasBg,
    rgb_color bg)
{
    fHasFg = hasFg;
    fFg = fg;
    fHasBg = hasBg;
    fBg = bg;
    rgb_color bgc = hasBg ? bg : grid_default_bg();
    SetViewColor(bgc);
    SetLowColor(bgc);
    SetHighColor(hasFg ? fg : grid_default_fg());
    Invalidate();
}

void RsfTreeView::UpdateRowHeights()
{
    fRowHeights.assign(fVisible.size(), fDefaultRowHeight);
    BFont font(*be_plain_font);
    font_height fh{};
    font.GetHeight(&fh);
    float lineHeight = std::ceil(fh.ascent + fh.descent + fh.leading);
    if (lineHeight <= 0.0f)
        lineHeight = 16.0f;
    for (size_t vi = 0; vi < fVisible.size(); ++vi) {
        const Node& node = fNodes[fVisible[vi]];
        int32_t h = node.explicitHeight > 0 ? node.explicitHeight
            : fDefaultRowHeight;
        if (fWordWrap) {
            for (size_t c = 0; c < node.cells.size(); ++c) {
                const RsfGridCellMarkup& m = node.cells[c];
                if (m.progress >= 0)
                    continue;
                int32_t w = c < fWidths.size() ? fWidths[c] : 0;
                if (w <= 16)
                    continue;
                BFont cellFont(*be_plain_font);
                if (m.bold)
                    cellFont.SetFace(B_BOLD_FACE);
                float avail = (float)(w - 8);
                if (c == 0)
                    avail -= (float)(node.depth * 16 + (node.children.empty() ? 0 : 14));
                if (avail < 8.0f)
                    avail = 8.0f;
                std::vector<std::string> lines = grid_wrap_text(cellFont, m.text, avail);
                int32_t needed = (int32_t)std::ceil(lineHeight * (float)lines.size()) + 6;
                h = std::max(h, needed);
            }
        }
        fRowHeights[vi] = std::max(1, h);
    }
}

void RsfTreeView::ComputeLayout()
{
    if (fVisibleTops.size() != fVisible.size())
        RebuildVisible();
    BRect bounds = Bounds();
    int32_t w = std::max(1, (int32_t)std::lround(bounds.Width()));
    int32_t h = std::max(1, (int32_t)std::lround(bounds.Height()));
    BFont plain(*be_plain_font);
    font_height fh{};
    plain.GetHeight(&fh);
    float fontH = std::ceil(fh.ascent + fh.descent + fh.leading);
    fHeaderHeight = fHasHeader ? std::max(24, (int32_t)fontH + 10) : 0;
    const int32_t barSize = 14;
    bool vbar = false;
    bool hbar = false;
    std::vector<int32_t> widths;
    for (int iter = 0; iter < 4; ++iter) {
        int32_t viewportW = std::max(1, w - (vbar ? barSize : 0));
        widths = grid_fit_columns(fColumns, viewportW);
        int32_t totalW = 0;
        for (int32_t cw : widths)
            totalW += cw;
        bool newHbar = totalW > viewportW;
        fWidths = widths;
        UpdateRowHeights();
        int32_t contentH = 0;
        for (int32_t rh : fRowHeights)
            contentH += rh;
        int32_t viewportH = std::max(1, h - fHeaderHeight - (newHbar ? barSize : 0));
        bool newVbar = fShowScrollbar && contentH > viewportH;
        if (newHbar == hbar && newVbar == vbar) {
            hbar = newHbar;
            vbar = newVbar;
            break;
        }
        hbar = newHbar;
        vbar = newVbar;
    }
    fViewportW = std::max(1, w - (vbar ? barSize : 0));
    fWidths = grid_fit_columns(fColumns, fViewportW);
    fColLeft.assign(fColumns.size(), 0);
    int32_t totalW = 0;
    for (size_t i = 0; i < fWidths.size(); ++i) {
        fColLeft[i] = totalW;
        totalW += fWidths[i];
    }
    fContentW = totalW;
    UpdateRowHeights();
    int32_t contentH = 0;
    for (int32_t rh : fRowHeights)
        contentH += rh;
    fContentH = contentH;
    fHBar = totalW > fViewportW;
    fViewportH = std::max(1, h - fHeaderHeight - (fHBar ? barSize : 0));
    fVBar = fShowScrollbar && fContentH > fViewportH;
    if (fVBar != vbar) {
        fViewportW = std::max(1, w - (fVBar ? barSize : 0));
        fWidths = grid_fit_columns(fColumns, fViewportW);
        fColLeft.assign(fColumns.size(), 0);
        totalW = 0;
        for (size_t i = 0; i < fWidths.size(); ++i) {
            fColLeft[i] = totalW;
            totalW += fWidths[i];
        }
        fContentW = totalW;
        UpdateRowHeights();
        contentH = 0;
        for (int32_t rh : fRowHeights)
            contentH += rh;
        fContentH = contentH;
        fHBar = totalW > fViewportW;
        fViewportH = std::max(1, h - fHeaderHeight - (fHBar ? barSize : 0));
        fVBar = fShowScrollbar && fContentH > fViewportH;
    }
    fScrollX = std::clamp(fScrollX, 0, std::max(0, fContentW - fViewportW));
    fScrollY = std::clamp(fScrollY, 0, std::max(0, fContentH - fViewportH));
    fBodyRect = BRect(0, (float)fHeaderHeight,
        (float)std::max(0, fViewportW - 1),
        (float)std::max(0, fHeaderHeight + fViewportH - 1));
    if (fVScroll != nullptr) {
        if (fVBar) {
            fVScroll->MoveTo((float)(w - barSize), (float)fHeaderHeight);
            fVScroll->ResizeTo((float)barSize, (float)std::max(1, fViewportH));
            fVScroll->Update(fScrollY, std::max(0, fContentH - fViewportH),
                fViewportH);
            rsf_set_view_shown(fVScroll, true);
        } else {
            rsf_set_view_shown(fVScroll, false);
        }
    }
    if (fHScroll != nullptr) {
        if (fHBar) {
            fHScroll->MoveTo(0.0f, (float)(fHeaderHeight + fViewportH));
            fHScroll->ResizeTo((float)std::max(1, fViewportW), (float)barSize);
            fHScroll->Update(fScrollX, std::max(0, fContentW - fViewportW),
                fViewportW);
            rsf_set_view_shown(fHScroll, true);
        } else {
            rsf_set_view_shown(fHScroll, false);
        }
    }
}

bool RsfTreeView::IsTopSelected(int32_t top) const
{
    if (fNoSelection)
        return false;
    return std::find(fSelectedTops.begin(), fSelectedTops.end(), top)
        != fSelectedTops.end();
}

int32_t RsfTreeView::VisibleIndexAtY(float y) const
{
    if (y < (float)fHeaderHeight)
        return -1;
    float contentY = y - (float)fHeaderHeight + (float)fScrollY;
    if (contentY < 0.0f)
        return -1;
    float top = 0.0f;
    for (size_t i = 0; i < fRowHeights.size(); ++i) {
        float bottom = top + (float)fRowHeights[i];
        if (contentY >= top && contentY < bottom)
            return (int32_t)i;
        top = bottom;
    }
    return -1;
}

int32_t RsfTreeView::VisibleIndexForNode(int32_t nodeIndex) const
{
    for (size_t i = 0; i < fVisible.size(); ++i) {
        if (fVisible[i] == nodeIndex)
            return (int32_t)i;
    }
    return -1;
}

void RsfTreeView::Draw(BRect updateRect)
{
    (void)updateRect;
    BRect bounds = Bounds();
    int32_t w = std::max(1, (int32_t)std::lround(bounds.Width()));
    int32_t h = std::max(1, (int32_t)std::lround(bounds.Height()));
    SetDrawingMode(B_OP_COPY);
    rgb_color bg = fHasBg ? fBg : grid_default_bg();
    rgb_color fg = fHasFg ? fFg
        : (fHasBg ? grid_contrast(bg) : grid_default_fg());
    bg.alpha = 255;
    fg.alpha = 255;
    SetHighColor(bg);
    FillRect(BRect(0, 0, (float)w, (float)h));
    rgb_color gridColor = control_border();
    gridColor.alpha = 190;
    rgb_color selBg = highlight_color();
    selBg.alpha = 255;
    rgb_color selFg = grid_contrast(selBg);
    rgb_color headerBg = panel_bg();
    headerBg.alpha = 255;

    if (fHasHeader && fHeaderHeight > 0 && !fColumns.empty()) {
        BRect hdr(0, 0, (float)std::max(0, fViewportW - 1),
            (float)(fHeaderHeight - 1));
        PushState();
        ClipToRect(hdr);
        SetHighColor(headerBg);
        FillRect(hdr);
        BFont headerFont(*be_plain_font);
        headerFont.SetFace(B_BOLD_FACE);
        SetFont(&headerFont);
        font_height fh{};
        headerFont.GetHeight(&fh);
        for (size_t c = 0; c < fColumns.size(); ++c) {
            float left = (float)fColLeft[c] - (float)fScrollX;
            float right = left + (float)fWidths[c];
            if (right <= 0.0f || left >= (float)fViewportW)
                continue;
            BRect cell(left, 0, right - 1.0f, (float)(fHeaderHeight - 1));
            PushState();
            ClipToRect(cell);
            const std::string& title = fColumns[c].title;
            float tw = headerFont.StringWidth(title.c_str());
            float x = cell.left + 6.0f;
            int32_t align = fColumns[c].align;
            if (align == 1)
                x = std::max(cell.left + 6.0f, cell.right - 6.0f - tw);
            else if (align == 2)
                x = std::max(cell.left + 6.0f,
                    (cell.left + cell.right - tw) / 2.0f);
            float baseline = std::round((cell.top + cell.bottom
                + fh.ascent - fh.descent) / 2.0f);
            SetHighColor(fg);
            DrawString(title.c_str(), BPoint(x, baseline));
            PopState();
            if (fShowGrid && c > 0) {
                SetHighColor(gridColor);
                SetPenSize(1.0f);
                StrokeLine(BPoint(std::floor(left) + 0.5f, 3.0f),
                    BPoint(std::floor(left) + 0.5f, (float)(fHeaderHeight - 4)));
            }
        }
        PopState();
        SetHighColor(gridColor);
        SetPenSize(1.0f);
        StrokeLine(BPoint(0, (float)fHeaderHeight - 0.5f),
            BPoint((float)std::max(0, fViewportW - 1),
                (float)fHeaderHeight - 0.5f));
    }

    BRect body(0, (float)fHeaderHeight,
        (float)std::max(0, fViewportW - 1),
        (float)(fHeaderHeight + fViewportH - 1));
    PushState();
    ClipToRect(body);
    SetHighColor(bg);
    FillRect(body);
    float yTop = 0.0f;
    for (size_t vi = 0; vi < fVisible.size(); ++vi) {
        const Node& node = fNodes[fVisible[vi]];
        float height = (float)fRowHeights[vi];
        float top = (float)fHeaderHeight + yTop - (float)fScrollY;
        yTop += height;
        if (top + height <= (float)fHeaderHeight
            || top >= (float)(fHeaderHeight + fViewportH))
            continue;
        bool selected = IsTopSelected(node.top);
        BRect rowRect(0, top, (float)std::max(0, fViewportW - 1),
            top + height - 1.0f);
        if (selected) {
            SetHighColor(selBg);
            FillRect(rowRect);
        }
        for (size_t c = 0; c < fColumns.size(); ++c) {
            float left = (float)fColLeft[c] - (float)fScrollX;
            float cw = (float)fWidths[c];
            if (left + cw <= 0.0f || left >= (float)fViewportW)
                continue;
            BRect cell(left, top, left + cw - 1.0f, top + height - 1.0f);
            RsfGridCellMarkup empty;
            const RsfGridCellMarkup& markup = c < node.cells.size()
                ? node.cells[c] : empty;
            int32_t indent = 0;
            if (c == 0) {
                float baseX = cell.left + 4.0f + (float)(node.depth * 16);
                if (!node.children.empty()) {
                    float cy = std::round((cell.top + cell.bottom) / 2.0f);
                    float triX = baseX + 4.0f;
                    rgb_color triColor = selected ? selFg : fg;
                    SetHighColor(triColor);
                    if (node.expanded) {
                        BPoint p[3] = {
                            BPoint(triX, cy - 2.0f),
                            BPoint(triX + 8.0f, cy - 2.0f),
                            BPoint(triX + 4.0f, cy + 3.0f),
                        };
                        FillTriangle(p[0], p[1], p[2]);
                    } else {
                        BPoint p[3] = {
                            BPoint(triX, cy - 4.0f),
                            BPoint(triX + 4.0f, cy),
                            BPoint(triX, cy + 4.0f),
                        };
                        FillTriangle(p[0], p[1], p[2]);
                    }
                }
                indent = node.depth * 16 + (node.children.empty() ? 0 : 14);
            }
            grid_draw_cell(this, cell, markup, &fColumns[c], selected, selBg,
                selFg, bg, fg, fWordWrap, true, fShowGrid, gridColor,
                indent);
            if (fShowGrid && c > 0) {
                SetHighColor(gridColor);
                SetPenSize(1.0f);
                StrokeLine(BPoint(std::floor(left) + 0.5f, top),
                    BPoint(std::floor(left) + 0.5f, top + height));
            }
        }
        if (fShowGrid) {
            SetHighColor(gridColor);
            SetPenSize(1.0f);
            StrokeLine(BPoint(0, std::floor(top + height) - 0.5f),
                BPoint((float)std::max(0, fViewportW - 1),
                    std::floor(top + height) - 0.5f));
        }
    }
    if (fCursorTop >= 0 && !fNoSelection && IsFocus()) {
        float y = 0.0f;
        for (size_t vi = 0; vi < fVisible.size(); ++vi) {
            const Node& node = fNodes[fVisible[vi]];
            float height = (float)fRowHeights[vi];
            if (node.top == fCursorTop) {
                float top = (float)fHeaderHeight + y - (float)fScrollY;
                if (top + height > (float)fHeaderHeight
                    && top < (float)(fHeaderHeight + fViewportH)) {
                    BRect focus(0.5f, top + 0.5f,
                        (float)std::max(0, fViewportW - 1) - 0.5f,
                        top + height - 1.5f);
                    SetHighColor(highlight_color());
                    SetPenSize(1.0f);
                    StrokeRect(focus);
                }
                break;
            }
            y += height;
        }
    }
    PopState();
    if (fVBar && fHBar) {
        BRect corner((float)(w - 14), (float)(fHeaderHeight + fViewportH),
            (float)(w - 1), (float)(h - 1));
        SetHighColor(panel_bg());
        FillRect(corner);
    }
}

void RsfTreeView::ScrollToPos(int32_t x, int32_t y)
{
    int32_t maxX = std::max(0, fContentW - fViewportW);
    int32_t maxY = std::max(0, fContentH - fViewportH);
    x = std::clamp(x, 0, maxX);
    y = std::clamp(y, 0, maxY);
    if (x == fScrollX && y == fScrollY)
        return;
    fScrollX = x;
    fScrollY = y;
    if (fVScroll != nullptr && fVBar)
        fVScroll->Update(fScrollY, maxY, fViewportH);
    if (fHScroll != nullptr && fHBar)
        fHScroll->Update(fScrollX, maxX, fViewportW);
    Invalidate();
}

int32_t RsfTreeView::ScrollValue(bool vertical) const
{
    return vertical ? fScrollY : fScrollX;
}

int32_t RsfTreeView::ScrollMaxValue(bool vertical) const
{
    if (vertical)
        return std::max(0, fContentH - fViewportH);
    return std::max(0, fContentW - fViewportW);
}

int32_t RsfTreeView::ScrollPage(bool vertical) const
{
    return vertical ? fViewportH : fViewportW;
}

void RsfTreeView::SetScrollFromBar(bool vertical, int32_t value)
{
    if (vertical)
        ScrollToPos(fScrollX, value);
    else
        ScrollToPos(value, fScrollY);
}

void RsfTreeView::EnsureTopVisible(int32_t top)
{
    float y = 0.0f;
    for (size_t vi = 0; vi < fVisible.size(); ++vi) {
        const Node& node = fNodes[fVisible[vi]];
        float height = (float)fRowHeights[vi];
        if (node.top == top) {
            int32_t topPx = (int32_t)std::lround(y);
            int32_t bottomPx = (int32_t)std::lround(y + height);
            if (topPx < fScrollY)
                ScrollToPos(fScrollX, topPx);
            else if (bottomPx > fScrollY + fViewportH)
                ScrollToPos(fScrollX, bottomPx - fViewportH);
            return;
        }
        y += height;
    }
}

void RsfTreeView::MouseDown(BPoint where)
{
    MakeFocus(true);
    int32_t buttons = 0;
    int32_t modifiers = 0;
    const BMessage* msg = Window() != nullptr ? Window()->CurrentMessage()
        : nullptr;
    bool hasMsg = msg != nullptr
        && msg->FindInt32("buttons", &buttons) == B_OK;
    if (msg != nullptr) {
        if (!hasMsg)
            msg->FindInt32("buttons", &buttons);
        if (msg->FindInt32("modifiers", &modifiers) != B_OK)
            modifiers = (int32_t)::modifiers();
    } else {
        modifiers = (int32_t)::modifiers();
    }
    bool right = (buttons & B_SECONDARY_MOUSE_BUTTON) != 0;
    bool ctrl = (modifiers & B_CONTROL_KEY) != 0;
    bool shift = (modifiers & B_SHIFT_KEY) != 0;
    if (fHasHeader && where.y < (float)fHeaderHeight) {
        if (!right) {
            int32_t col = -1;
            float contentX = where.x + (float)fScrollX;
            for (size_t i = 0; i < fColLeft.size(); ++i) {
                if (contentX >= (float)fColLeft[i]
                    && contentX < (float)(fColLeft[i] + fWidths[i])) {
                    col = (int32_t)i;
                    break;
                }
            }
            if (col >= 0)
                Enqueue(RSF_EV_HEADER_CLICKED, col,
                    (int32_t)std::lround(where.x),
                    (int32_t)std::lround(where.y));
        }
        return;
    }
    int32_t vi = VisibleIndexAtY(where.y);
    if (vi < 0) {
        if (!right && !fNoSelection && !fSelectedTops.empty()) {
            fSelectedTops.clear();
            Enqueue(RSF_EV_SELECTION_CHANGED);
            Invalidate();
        }
        fCursorTop = -1;
        fLastClickTime = -1.0;
        fLastClickRow = -1;
        return;
    }
    int32_t nodeIndex = fVisible[vi];
    Node& node = fNodes[nodeIndex];
    // Expander triangle hit on the first column.
    int32_t col = -1;
    float contentX = where.x + (float)fScrollX;
    for (size_t i = 0; i < fColLeft.size(); ++i) {
        if (contentX >= (float)fColLeft[i]
            && contentX < (float)(fColLeft[i] + fWidths[i])) {
            col = (int32_t)i;
            break;
        }
    }
    if (!right && col == 0 && !node.children.empty()) {
        float left = (float)fColLeft[0] - (float)fScrollX;
        float triStart = left + 4.0f + (float)(node.depth * 16);
        float triEnd = triStart + 16.0f;
        if (where.x >= triStart && where.x <= triEnd) {
            node.expanded = !node.expanded;
            RebuildVisible();
            ComputeLayout();
            Invalidate();
            return;
        }
    }
    int32_t top = node.top;
    if (right) {
        Enqueue(RSF_EV_CONTEXT_REQUEST, top, (int32_t)std::lround(where.x),
            (int32_t)std::lround(where.y));
        return;
    }
    int32_t clicks = 1;
    double now = NowSeconds();
    if (fLastClickRow == top && fLastClickTime >= 0.0
        && now - fLastClickTime < 0.45) {
        clicks = 2;
        fLastClickTime = -1.0;
        fLastClickRow = -1;
    } else {
        fLastClickTime = now;
        fLastClickRow = top;
    }
    int32_t prevCursor = fCursorTop;
    fCursorTop = top;
    if (!fNoSelection) {
        std::vector<int32_t> before = fSelectedTops;
        if (ctrl) {
            auto it = std::find(fSelectedTops.begin(), fSelectedTops.end(), top);
            if (it == fSelectedTops.end())
                fSelectedTops.push_back(top);
            else
                fSelectedTops.erase(it);
        } else if (shift && prevCursor >= 0) {
            int32_t cur = prevCursor;
            int32_t lo = std::min(cur, top);
            int32_t hi = std::max(cur, top);
            fSelectedTops.clear();
            for (int32_t t = lo; t <= hi; ++t) {
                if (t >= 0 && (size_t)t < fRoots.size())
                    fSelectedTops.push_back(t);
            }
        } else {
            fSelectedTops.assign(1, top);
        }
        std::sort(fSelectedTops.begin(), fSelectedTops.end());
        fSelectedTops.erase(std::unique(fSelectedTops.begin(),
            fSelectedTops.end()), fSelectedTops.end());
        if (fSelectedTops != before)
            Enqueue(RSF_EV_SELECTION_CHANGED);
    }
    if (clicks >= 2)
        Enqueue(RSF_EV_ROW_DOUBLE_CLICKED, top, (int32_t)std::lround(where.x),
            (int32_t)std::lround(where.y));
    else
        Enqueue(RSF_EV_ROW_CLICKED, top, (int32_t)std::lround(where.x),
            (int32_t)std::lround(where.y));
    Invalidate();
}

void RsfTreeView::KeyDown(const char* bytes, int32_t numBytes)
{
    if (bytes == nullptr || numBytes <= 0 || fRoots.empty()) {
        BView::KeyDown(bytes, numBytes);
        return;
    }
    uint8_t c = (uint8_t)bytes[0];
    // Navigate top-level rows in order.
    int32_t count = (int32_t)fRoots.size();
    int32_t cur = fCursorTop >= 0 ? fCursorTop : 0;
    int32_t next = cur;
    int32_t pageRows = std::max(1, fViewportH / std::max(1, fDefaultRowHeight));
    bool handled = true;
    if (c == B_UP_ARROW)
        next = cur - 1;
    else if (c == B_DOWN_ARROW)
        next = cur + 1;
    else if (c == B_HOME)
        next = 0;
    else if (c == B_END)
        next = count - 1;
    else if (c == B_PAGE_UP)
        next = cur - pageRows;
    else if (c == B_PAGE_DOWN)
        next = cur + pageRows;
    else
        handled = false;
    if (!handled) {
        if (c != B_TAB && c != B_RETURN)
            BView::KeyDown(bytes, numBytes);
        return;
    }
    next = std::clamp(next, 0, count - 1);
    fCursorTop = next;
    if (!fNoSelection) {
        std::vector<int32_t> before = fSelectedTops;
        fSelectedTops.assign(1, next);
        if (before != fSelectedTops)
            Enqueue(RSF_EV_SELECTION_CHANGED);
    }
    EnsureTopVisible(next);
    Invalidate();
}

void RsfTreeView::MessageReceived(BMessage* message)
{
    if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED) {
        bool handled = false;
        grid_scroll_owner_parse(nullptr, this, message, handled);
        if (handled)
            return;
    }
    BView::MessageReceived(message);
}

// --- cell forwarding helpers ------------------------------------------------

static RsfTableView* rsf_table_for_cell_view(BView* view)
{
    if (view == nullptr)
        return nullptr;
    BView* parent = view->Parent();
    if (parent == nullptr)
        return nullptr;
    RsfTableCellHost* host = dynamic_cast<RsfTableCellHost*>(parent);
    if (host == nullptr)
        return nullptr;
    return host->fOwner;
}

bool rsf_cell_forward_mouse_down(BView* view, BPoint where)
{
    RsfTableView* table = rsf_table_for_cell_view(view);
    if (table == nullptr)
        return false;
    table->HandleCellMouseDown(view, where);
    return true;
}

bool rsf_cell_forward_wheel(BView* view, const BMessage* message)
{
    RsfTableView* table = rsf_table_for_cell_view(view);
    if (table == nullptr)
        return false;
    return table->HandleCellWheel(message);
}

class RsfMenuItem : public BMenuItem {
public:
    RsfMenuItem(const char* label, uint64_t node, uint64_t window,
        int32_t index)
        : BMenuItem(label, new BMessage('rscm')),
          fNode(node), fWindow(window), fIndex(index)
    {
    }

    uint64_t fNode;
    uint64_t fWindow;
    int32_t fIndex;

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        SetMarked(true);
        if (Menu() != nullptr)
            Menu()->Invalidate();
        RsfHaikuEvent event{};
        event.kind = RSF_EV_COMBO_CHANGED;
        event.node = fNode;
        event.window = fWindow;
        event.x = fIndex;
        enqueue_event(event);
        return B_OK;
    }
};

class RsfSlider : public BSlider {
public:
    RsfSlider(uint64_t node, uint64_t window)
        : BSlider(BRect(0, 0, 0, 0), "rsfusion-slider", "",
              new BMessage('rssl'), 0, 99),
          fNode(node), fWindow(window)
    {
        SetLimitLabels("", "");
        SetHashMarks(B_HASH_MARKS_NONE);
        fReady = true;
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fSuppress = false;
    bool fReady = false;
    int32_t fLastNotified = 0;

    void SetValue(int32_t value) override
    {
        BSlider::SetValue(value);
        if (fReady && !fSuppress && Value() != fLastNotified) {
            fLastNotified = Value();
            RsfHaikuEvent event{};
            event.kind = RSF_EV_VALUE_CHANGED;
            event.node = fNode;
            event.window = fWindow;
            event.ival = Value();
            enqueue_event(event);
        }
    }

    void SetValueQuiet(int32_t value)
    {
        bool previous = fSuppress;
        fSuppress = true;
        BSlider::SetValue(value);
        fLastNotified = Value();
        fSuppress = previous;
    }

    void MouseUp(BPoint where) override
    {
        BSlider::MouseUp(where);
        if (!fSuppress && Value() != fLastNotified) {
            fLastNotified = Value();
            RsfHaikuEvent event{};
            event.kind = RSF_EV_VALUE_CHANGED;
            event.node = fNode;
            event.window = fWindow;
            event.ival = Value();
            enqueue_event(event);
        }
    }

    void SetEnabledState(bool enabled)
    {
        SetEnabled(enabled);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 140.0f;
        if (height != nullptr)
            *height = 24.0f;
    }
};

class RsfScrollBarView : public BView {
public:
    RsfScrollBarView(BRect frame, uint64_t node, uint64_t window,
        bool horizontal)
        : BView(frame, "rsfusion-scrollbar", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window), fHorizontal(horizontal)
    {
        SetViewColor(panel_bg());
        SetEventMask(B_POINTER_EVENTS, B_NO_POINTER_HISTORY);
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fHorizontal;
    int32_t fMin = 0;
    int32_t fMax = 100;
    int32_t fValue = 0;
    int32_t fPageStep = 10;
    bool fEnabled = true;
    bool fDragging = false;
    float fDragOffset = 0.0f;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};

    float AxisLength() const
    {
        BRect bounds = Bounds();
        return fHorizontal ? bounds.Width() : bounds.Height();
    }

    float AxisPos(BPoint where) const
    {
        return fHorizontal ? where.x : where.y;
    }

    float ThumbLength() const
    {
        BRect bounds = Bounds();
        float track = std::max(1.0f, (fHorizontal ? bounds.Width() : bounds.Height()) - 4.0f);
        int32_t range = std::max(0, fMax - fMin);
        float fraction = 1.0f;
        if (range + std::max(1, fPageStep) > 0)
            fraction = (float)std::max(1, fPageStep) / (float)(range + std::max(1, fPageStep));
        return std::clamp(track * fraction, 12.0f, track);
    }

    float ThumbStart() const
    {
        BRect bounds = Bounds();
        float track = std::max(1.0f, (fHorizontal ? bounds.Width() : bounds.Height()) - 4.0f);
        float thumb = ThumbLength();
        float travel = std::max(0.0f, track - thumb);
        int32_t range = std::max(0, fMax - fMin);
        float fraction = range > 0
            ? (float)(std::clamp(fValue, fMin, fMax) - fMin) / (float)range
            : 0.0f;
        return 2.0f + travel * fraction;
    }

    int32_t ValueForPos(float pos) const
    {
        BRect bounds = Bounds();
        float track = std::max(1.0f, (fHorizontal ? bounds.Width() : bounds.Height()) - 4.0f);
        float thumb = ThumbLength();
        float travel = std::max(1.0f, track - thumb);
        float fraction = std::clamp((pos - 2.0f - thumb * 0.5f) / travel, 0.0f, 1.0f);
        int32_t range = std::max(0, fMax - fMin);
        return fMin + (int32_t)std::lround(fraction * range);
    }

    void NotifyValue(int32_t value)
    {
        value = std::clamp(value, std::min(fMin, fMax), std::max(fMin, fMax));
        if (value == fValue)
            return;
        fValue = value;
        Invalidate();
        RsfHaikuEvent event{};
        event.kind = RSF_EV_VALUE_CHANGED;
        event.node = fNode;
        event.window = fWindow;
        event.ival = value;
        enqueue_event(event);
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        rgb_color bg = fHasBg ? fBg : control_bg();
        rgb_color border = control_border();
        border.alpha = 255;
        SetHighColor(bg);
        FillRect(bounds);
        SetHighColor(border);
        SetPenSize(1.0f);
        StrokeRect(bounds.InsetByCopy(0.5f, 0.5f));
        float thumbLen = ThumbLength();
        float thumbStart = ThumbStart();
        BRect thumb;
        if (fHorizontal)
            thumb = BRect(thumbStart, 3.0f, thumbStart + thumbLen - 1.0f,
                std::max(4.0f, bounds.Height() - 4.0f));
        else
            thumb = BRect(3.0f, thumbStart,
                std::max(4.0f, bounds.Width() - 4.0f),
                thumbStart + thumbLen - 1.0f);
        rgb_color thumbColor = fHasFg ? fFg : highlight_color();
        if (!fEnabled)
            thumbColor.alpha = 140;
        SetHighColor(thumbColor);
        FillRoundRect(thumb, 3.0f, 3.0f);
    }

    void MouseDown(BPoint where) override
    {
        if (!fEnabled)
            return;
        MakeFocus(true);
        float pos = AxisPos(where);
        float thumbLen = ThumbLength();
        float thumbStart = ThumbStart();
        if (pos >= thumbStart && pos <= thumbStart + thumbLen) {
            fDragging = true;
            fDragOffset = pos - thumbStart;
        } else {
            int32_t next = ValueForPos(pos);
            if (next > fValue)
                next = std::min(next, fValue + fPageStep);
            else if (next < fValue)
                next = std::max(next, fValue - fPageStep);
            NotifyValue(next);
            fDragging = true;
            fDragOffset = thumbLen * 0.5f;
        }
    }

    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override
    {
        (void)transit;
        (void)drag;
        if (!fDragging)
            return;
        float pos = AxisPos(where) - fDragOffset;
        BRect bounds = Bounds();
        float track = std::max(1.0f, (fHorizontal ? bounds.Width() : bounds.Height()) - 4.0f);
        float thumbLen = ThumbLength();
        float travel = std::max(1.0f, track - thumbLen);
        float fraction = std::clamp((pos - 2.0f) / travel, 0.0f, 1.0f);
        int32_t range = std::max(0, fMax - fMin);
        NotifyValue(fMin + (int32_t)std::lround(fraction * range));
    }

    void MouseUp(BPoint where) override
    {
        (void)where;
        fDragging = false;
    }

    void FrameResized(float width, float height) override
    {
        (void)width;
        (void)height;
        Invalidate();
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (fHorizontal) {
            if (width != nullptr)
                *width = 160.0f;
            if (height != nullptr)
                *height = 16.0f;
        } else {
            if (width != nullptr)
                *width = 16.0f;
            if (height != nullptr)
                *height = 100.0f;
        }
    }
};

class RsfArrowView : public BView {
public:
    RsfArrowView(uint64_t node, uint64_t window, RsfSpinBoxView* owner,
        bool up)
        : BView(BRect(0, 0, 0, 0), "rsfusion-arrow", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fNode(node), fWindow(window), fOwner(owner), fUp(up)
    {
        SetViewColor(control_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    RsfSpinBoxView* fOwner;
    bool fUp;
    bool fEnabled = true;

    void Draw(BRect updateRect) override;
    void MouseDown(BPoint where) override;
};

class RsfSpinBoxView : public BView {
public:
    RsfSpinBoxView(BRect frame, uint64_t node, uint64_t window, bool isFloat)
        : BView(frame, "rsfusion-spin", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window), fIsFloat(isFloat)
    {
        SetViewColor(control_bg());
        fText = new RsfTextView(BRect(frame.left + 2, frame.top + 2,
            frame.right - 20, frame.bottom - 2), node, window, true, false);
        fText->SetViewColor(control_bg());
        AddChild(fText);
        fUp = new RsfArrowView(node, window, this, true);
        fDown = new RsfArrowView(node, window, this, false);
        AddChild(fUp);
        AddChild(fDown);
        syncText();
        LayoutView();
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fIsFloat;
    bool fEnabled = true;
    RsfTextView* fText = nullptr;
    RsfArrowView* fUp = nullptr;
    RsfArrowView* fDown = nullptr;
    int32_t fMinI = 0, fMaxI = 99, fValueI = 0;
    double fMinF = 0.0, fMaxF = 99.99, fValueF = 0.0;
    int32_t fDecimals = 2;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};

    void LayoutView()
    {
        BRect bounds = Bounds();
        float arrowW = 18.0f;
        fText->MoveTo(2.0f, 2.0f);
        fText->ResizeTo(std::max(1.0f, bounds.Width() - arrowW - 4.0f),
            std::max(1.0f, bounds.Height() - 4.0f));
        float half = std::floor(bounds.Height() / 2.0f);
        fUp->MoveTo(std::max(0.0f, bounds.Width() - arrowW), 2.0f);
        fUp->ResizeTo(arrowW, std::max(1.0f, half - 2.0f));
        fDown->MoveTo(std::max(0.0f, bounds.Width() - arrowW), half);
        fDown->ResizeTo(arrowW, std::max(1.0f, bounds.Height() - half - 2.0f));
    }

    void FrameResized(float width, float height) override
    {
        (void)width;
        (void)height;
        LayoutView();
        Invalidate();
    }

    std::string formattedValue() const
    {
        if (fIsFloat)
            return format_float(fValueF, fDecimals);
        return std::to_string(fValueI);
    }

    void syncText()
    {
        if (fText != nullptr)
            fText->SetTextQuiet(formattedValue());
    }

    void SetIntRange(int32_t min, int32_t max)
    {
        fMinI = min;
        if (fMaxI < fMinI) fMaxI = fMinI;
        fMaxI = std::max(min, max);
        fValueI = std::clamp(fValueI, std::min(fMinI, fMaxI), std::max(fMinI, fMaxI));
        syncText();
    }

    void SetIntValue(int32_t value)
    {
        fValueI = std::clamp(value, std::min(fMinI, fMaxI), std::max(fMinI, fMaxI));
        syncText();
    }

    void SetFloatRange(double min, double max)
    {
        fMinF = min;
        fMaxF = std::max(min, max);
        fValueF = std::clamp(fValueF, std::min(fMinF, fMaxF), std::max(fMinF, fMaxF));
        syncText();
    }

    void SetFloatValue(double value)
    {
        fValueF = std::clamp(value, std::min(fMinF, fMaxF), std::max(fMinF, fMaxF));
        syncText();
    }

    void SetDecimals(int32_t decimals)
    {
        fDecimals = std::clamp(decimals, 0, 20);
        syncText();
    }

    void step(int32_t direction)
    {
        if (!fEnabled)
            return;
        if (fIsFloat) {
            double stepValue = 0.01;
            if (fDecimals <= 2)
                stepValue = 1.0 / std::pow(10.0, std::max(1, fDecimals));
            double next = std::clamp(fValueF + direction * stepValue,
                std::min(fMinF, fMaxF), std::max(fMinF, fMaxF));
            if (next == fValueF)
                return;
            fValueF = next;
            syncText();
            RsfHaikuEvent event{};
            event.kind = RSF_EV_VALUE_CHANGED_FLOAT;
            event.node = fNode;
            event.window = fWindow;
            event.dval = next;
            enqueue_event(event);
        } else {
            int32_t next = std::clamp(fValueI + direction,
                std::min(fMinI, fMaxI), std::max(fMinI, fMaxI));
            if (next == fValueI)
                return;
            fValueI = next;
            syncText();
            RsfHaikuEvent event{};
            event.kind = RSF_EV_VALUE_CHANGED;
            event.node = fNode;
            event.window = fWindow;
            event.ival = next;
            enqueue_event(event);
        }
        Invalidate();
        if (fUp != nullptr) fUp->Invalidate();
        if (fDown != nullptr) fDown->Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        rgb_color bg = fHasBg ? fBg : control_bg();
        rgb_color border = control_border();
        border.alpha = 255;
        SetHighColor(bg);
        FillRect(bounds);
        SetHighColor(border);
        SetPenSize(1.0f);
        StrokeRect(BRect(0.5f, 0.5f, bounds.Width() - 0.5f,
            bounds.Height() - 0.5f));
    }

    void SetEnabledState(bool enabled)
    {
        fEnabled = enabled;
        if (fText != nullptr)
            fText->SetEnabledState(enabled);
        if (fUp != nullptr) {
            fUp->fEnabled = enabled;
            fUp->Invalidate();
        }
        if (fDown != nullptr) {
            fDown->fEnabled = enabled;
            fDown->Invalidate();
        }
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BView::MessageReceived(message);
    }

    void SetColors(bool hasFg, rgb_color fg, bool hasBg, rgb_color bg)
    {
        fHasFg = hasFg;
        fHasBg = hasBg;
        fFg = fg;
        fBg = bg;
        if (fText != nullptr)
            fText->SetTextColors(hasFg, fg, hasBg, bg);
        if (hasBg) {
            SetViewColor(bg);
            if (fUp != nullptr) fUp->SetViewColor(bg);
            if (fDown != nullptr) fDown->SetViewColor(bg);
        }
        Invalidate();
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 100.0f;
        if (height != nullptr)
            *height = 28.0f;
    }
};

void RsfArrowView::Draw(BRect updateRect)
{
    (void)updateRect;
    SetDrawingMode(B_OP_COPY);
    BRect bounds = Bounds();
    rgb_color arrowColor = control_fg();
    if (fOwner != nullptr && fOwner->fHasFg)
        arrowColor = fOwner->fFg;
    SetHighColor(fEnabled ? arrowColor : control_border());
    BPoint points[3];
    float cx = bounds.Width() / 2.0f;
    float cy = bounds.Height() / 2.0f;
    if (fUp) {
        points[0] = BPoint(cx, cy - 3.0f);
        points[1] = BPoint(cx - 4.0f, cy + 3.0f);
        points[2] = BPoint(cx + 4.0f, cy + 3.0f);
    } else {
        points[0] = BPoint(cx, cy + 3.0f);
        points[1] = BPoint(cx - 4.0f, cy - 3.0f);
        points[2] = BPoint(cx + 4.0f, cy - 3.0f);
    }
    FillTriangle(points[0], points[1], points[2]);
}

void RsfArrowView::MouseDown(BPoint where)
{
    (void)where;
    if (fOwner != nullptr && fEnabled)
        fOwner->step(fUp ? 1 : -1);
}

class RsfProgressView : public BView {
public:
    RsfProgressView(BRect frame, uint64_t node, uint64_t window)
        : BView(frame, "rsfusion-progress", B_FOLLOW_NONE, B_WILL_DRAW),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    int32_t fMin = 0;
    int32_t fMax = 100;
    int32_t fValue = 0;
    bool fTextVisible = true;
    bool fSelected = false;
    bool fHasFg = false;
    bool fHasBg = false;
    rgb_color fFg{};
    rgb_color fBg{};

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        rgb_color bg = fHasBg ? fBg : control_bg();
        rgb_color fill = fHasFg ? fFg : highlight_color();
        rgb_color border = control_border();
        rgb_color textColor = grid_contrast_text(bg);
        if (fSelected) {
            // Match the legacy owner-drawn selected progress cell: a tinted
            // track derived from the selection colours, with a solid selection
            // fill and contrast text, instead of a white block on the row.
            bg = grid_blend(fFg, fBg, 0.25f);
            fill = fBg;
            border = grid_blend(fFg, fBg, 0.55f);
            textColor = grid_contrast_text(bg);
        }
        bg.alpha = 255;
        fill.alpha = 255;
        border.alpha = 255;
        textColor.alpha = 255;
        SetHighColor(bg);
        FillRect(bounds);
        SetHighColor(border);
        SetPenSize(1.0f);
        StrokeRect(bounds.InsetByCopy(0.5f, 0.5f));
        int32_t range = std::max(1, fMax - fMin);
        float fraction = std::clamp((float)(std::clamp(fValue, fMin, fMax) - fMin)
            / (float)range, 0.0f, 1.0f);
        BRect inner = bounds.InsetByCopy(3.0f, 3.0f);
        if (inner.Width() > 0 && inner.Height() > 0) {
            SetHighColor(fill);
            FillRect(BRect(inner.left, inner.top,
                inner.left + inner.Width() * fraction, inner.bottom));
        }
        if (fTextVisible) {
            BFont font(*be_plain_font);
            SetFont(&font);
            font_height fh{};
            font.GetHeight(&fh);
            int percent = (int)std::lround(fraction * 100.0f);
            std::string label = std::to_string(percent) + "%";
            float width = font.StringWidth(label.c_str());
            float x = std::max(2.0f, (bounds.Width() - width) / 2.0f);
            float baseline = std::round((bounds.Height() + fh.ascent - fh.descent) / 2.0f);
            SetHighColor(textColor);
            DrawString(label.c_str(), BPoint(x, baseline));
        }
    }

    void MouseDown(BPoint where) override
    {
        if (rsf_cell_forward_mouse_down(this, where))
            return;
        BView::MouseDown(where);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_MOUSE_WHEEL_CHANGED
            && rsf_cell_forward_wheel(this, message))
            return;
        BView::MessageReceived(message);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 160.0f;
        if (height != nullptr)
            *height = 18.0f;
    }
};

class RsfTabBarView : public BView {
public:
    RsfTabBarView(BRect frame, uint64_t node, uint64_t window)
        : BView(frame, "rsfusion-tabbar", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
    }

    uint64_t fNode;
    uint64_t fWindow;
    std::vector<std::string> fTabs;
    int32_t fSelected = 0;
    bool fEnabled = true;

    float TabWidth(int32_t index) const
    {
        if (index < 0 || index >= (int32_t)fTabs.size())
            return 0.0f;
        BFont font(*be_plain_font);
        return std::ceil(font.StringWidth(fTabs[index].c_str())) + 22.0f;
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        SetHighColor(panel_bg());
        FillRect(bounds);
        if (fTabs.empty())
            return;
        BFont font(*be_plain_font);
        SetFont(&font);
        font_height fh{};
        font.GetHeight(&fh);
        float x = 0.0f;
        for (int32_t i = 0; i < (int32_t)fTabs.size(); ++i) {
            float w = TabWidth(i);
            BRect tab(x, 0.0f, x + w - 1.0f, bounds.Height() - 1.0f);
            bool selected = i == fSelected;
            SetHighColor(selected ? document_bg() : control_bg());
            FillRect(tab);
            SetHighColor(control_border());
            SetPenSize(1.0f);
            StrokeRect(BRect(tab.left + 0.5f, tab.top + 0.5f,
                tab.right - 0.5f, tab.bottom + 0.5f));
            if (selected) {
                SetHighColor(highlight_color());
                StrokeLine(BPoint(tab.left + 1.0f, tab.bottom - 1.0f),
                    BPoint(tab.right - 1.0f, tab.bottom - 1.0f));
            }
            SetHighColor(fEnabled ? control_fg() : control_border());
            float baseline = std::round((tab.Height() + fh.ascent - fh.descent) / 2.0f);
            DrawString(fTabs[i].c_str(), BPoint(tab.left + 11.0f, baseline));
            x += w;
        }
    }

    void MouseDown(BPoint where) override
    {
        if (!fEnabled || fTabs.empty())
            return;
        float x = 0.0f;
        for (int32_t i = 0; i < (int32_t)fTabs.size(); ++i) {
            float w = TabWidth(i);
            if (where.x >= x && where.x < x + w) {
                if (fSelected != i) {
                    fSelected = i;
                    Invalidate();
                }
                RsfHaikuEvent event{};
                event.kind = RSF_EV_TAB_CHANGED;
                event.node = fNode;
                event.window = fWindow;
                event.x = i;
                enqueue_event(event);
                return;
            }
            x += w;
        }
    }

    void GetPreferredSize(float* width, float* height) override
    {
        float total = 0.0f;
        for (int32_t i = 0; i < (int32_t)fTabs.size(); ++i)
            total += TabWidth(i);
        if (width != nullptr)
            *width = std::max(80.0f, total);
        if (height != nullptr)
            *height = 28.0f;
    }
};

class RsfSplitterView : public BView {
public:
    RsfSplitterView(BRect frame, uint64_t node, uint64_t window,
        bool horizontal)
        : BView(frame, "rsfusion-splitter", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fNode(node), fWindow(window), fHorizontal(horizontal)
    {
        SetViewColor(panel_bg());
        SetEventMask(B_POINTER_EVENTS, B_NO_POINTER_HISTORY);
    }

    ~RsfSplitterView() override
    {
        delete fCursor;
    }

    uint64_t fNode;
    uint64_t fWindow;
    bool fHorizontal;
    std::vector<int32_t> fDividers;
    BCursor* fCursor = nullptr;
    bool fHoverDivider = false;

    void SetLayout(bool horizontal, const int32_t* dividers, int32_t count)
    {
        fHorizontal = horizontal;
        fDividers.clear();
        if (dividers != nullptr && count > 0)
            fDividers.assign(dividers, dividers + count);
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        rgb_color bg = panel_bg();
        SetHighColor(bg);
        FillRect(bounds);
        rgb_color line = control_border();
        line.alpha = 220;
        SetHighColor(line);
        SetPenSize(1.0f);
        for (int32_t pos : fDividers) {
            if (fHorizontal) {
                float x = (float)pos;
                StrokeLine(BPoint(x, 2.0f), BPoint(x, bounds.Height() - 2.0f));
                SetHighColor(highlight_color());
                FillRoundRect(BRect(x - 1.5f, bounds.Height() / 2.0f - 10.0f,
                    x + 1.5f, bounds.Height() / 2.0f + 10.0f), 1.5f, 1.5f);
                SetHighColor(line);
            } else {
                float y = (float)pos;
                StrokeLine(BPoint(2.0f, y), BPoint(bounds.Width() - 2.0f, y));
                SetHighColor(highlight_color());
                FillRoundRect(BRect(bounds.Width() / 2.0f - 10.0f, y - 1.5f,
                    bounds.Width() / 2.0f + 10.0f, y + 1.5f), 1.5f, 1.5f);
                SetHighColor(line);
            }
        }
    }

    void SendMouse(int32_t kind, BPoint where)
    {
        RsfHaikuEvent event{};
        event.kind = kind;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        int32_t buttons = 0;
        if (BWindow* w = Window()) {
            if (BMessage* msg = w->CurrentMessage())
                msg->FindInt32("buttons", &buttons);
        }
        event.flags = buttons;
        enqueue_event(event);
    }

    void MouseDown(BPoint where) override
    {
        SendMouse(RSF_EV_MOUSE_DOWN, where);
    }

    void MouseUp(BPoint where) override
    {
        SendMouse(RSF_EV_MOUSE_UP, where);
    }

    void UpdateCursor(BPoint where)
    {
        bool over = false;
        float coord = fHorizontal ? where.x : where.y;
        for (int32_t pos : fDividers) {
            if (std::fabs(coord - (float)pos) <= 5.0f) {
                over = true;
                break;
            }
        }
        if (over == fHoverDivider)
            return;
        fHoverDivider = over;
        if (over) {
            if (fCursor == nullptr) {
                fCursor = new BCursor(fHorizontal
                    ? B_CURSOR_ID_RESIZE_EAST_WEST
                    : B_CURSOR_ID_RESIZE_NORTH_SOUTH);
            }
            SetViewCursor(fCursor);
        } else {
            SetViewCursor(nullptr);
        }
    }

    void MouseMoved(BPoint where, uint32_t transit, const BMessage* drag) override
    {
        (void)transit;
        (void)drag;
        UpdateCursor(where);
        SendMouse(RSF_EV_MOUSE_MOVE, where);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = 160.0f;
        if (height != nullptr)
            *height = 80.0f;
    }
};

class RsfCanvasView : public BView {
public:
    RsfCanvasView(uint64_t node, uint64_t window)
        : BView(BRect(0, 0, 0, 0), "rsfusion-canvas", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FULL_UPDATE_ON_RESIZE | B_NAVIGABLE
                  | B_FRAME_EVENTS | B_INPUT_METHOD_AWARE),
          fNode(node), fWindow(window)
    {
        SetViewColor(panel_bg());
        SetLowColor(panel_bg());
        SetHighColor(panel_fg());
        SetEventMask(B_POINTER_EVENTS, B_NO_POINTER_HISTORY);
    }

    ~RsfCanvasView() override
    {
        ClearBitmaps();
    }

    uint64_t fNode;
    uint64_t fWindow;
    std::vector<RsfHaikuDrawOp> fOps;
    std::string fText;
    std::string fData;
    std::vector<BBitmap*> fBitmaps;
    int32_t fRequestedW = 120;
    int32_t fRequestedH = 40;
    bool fWasFocus = false;
    bool fPreeditActive = false;

    void ClearBitmaps()
    {
        for (BBitmap* bitmap : fBitmaps)
            delete bitmap;
        fBitmaps.clear();
    }

    void setCanvas(int32_t width, int32_t height, const RsfHaikuDrawOp* ops,
        int32_t count, const char* text, int32_t textLen, const uint8_t* data,
        int32_t dataLen)
    {
        fRequestedW = std::clamp(width > 0 ? width : 120, 1, 1000000);
        fRequestedH = std::clamp(height > 0 ? height : 40, 1, 1000000);
        ClearBitmaps();
        fOps.clear();
        if (ops != nullptr && count > 0 && count <= 1000000)
            fOps.assign(ops, ops + count);
        fText.clear();
        if (text != nullptr && textLen > 0)
            fText.assign(text, (size_t)std::min<int32_t>(textLen, 64 * 1024 * 1024));
        fData.clear();
        if (data != nullptr && dataLen > 0)
            fData.assign((const char*)data, (size_t)std::min<int32_t>(dataLen, 64 * 1024 * 1024));
        fBitmaps.assign(fOps.size(), nullptr);
        for (size_t i = 0; i < fOps.size(); ++i) {
            const RsfHaikuDrawOp& op = fOps[i];
            if (op.kind != RSF_DRAW_IMAGE || op.data_len == 0)
                continue;
            uint64_t end = (uint64_t)op.data_off + (uint64_t)op.data_len;
            if (end <= (uint64_t)fData.size()
                && op.data_len <= (uint32_t)std::numeric_limits<int32_t>::max()) {
                fBitmaps[i] = create_rgba_bitmap(
                    (const uint8_t*)fData.data() + (size_t)op.data_off,
                    (int32_t)op.data_len, op.image_w, op.image_h);
            }
        }
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        SetPenSize(1.0f);
        int32_t strokeWidth = 1;
        BFont currentFont(*be_plain_font);
        int clipDepth = 0;

        for (size_t i = 0; i < fOps.size(); ++i) {
            const RsfHaikuDrawOp& op = fOps[i];
            rgb_color color = make_color(op.r, op.g, op.b, op.a);
            switch (op.kind) {
                case RSF_DRAW_CLEAR:
                    SetDrawingMode(B_OP_COPY);
                    SetHighColor(color);
                    FillRect(Bounds());
                    break;
                case RSF_DRAW_SET_STROKE_WIDTH:
                    strokeWidth = std::max(1, op.stroke_width);
                    break;
                case RSF_DRAW_LINE:
                    SetDrawingMode(B_OP_COPY);
                    SetHighColor(color);
                    SetPenSize((float)strokeWidth);
                    StrokeLine(BPoint((float)op.x1, (float)op.y1),
                        BPoint((float)op.x2, (float)op.y2));
                    break;
                case RSF_DRAW_RECT: {
                    BRect rect((float)op.x, (float)op.y,
                        (float)op.x + (float)op.w, (float)op.y + (float)op.h);
                    SetDrawingMode(B_OP_COPY);
                    SetHighColor(color);
                    if (op.flags != 0) {
                        FillRect(rect);
                    } else {
                        SetPenSize((float)strokeWidth);
                        StrokeRect(rect);
                    }
                    break;
                }
                case RSF_DRAW_ELLIPSE: {
                    BRect rect((float)op.x, (float)op.y,
                        (float)op.x + (float)op.w, (float)op.y + (float)op.h);
                    SetDrawingMode(B_OP_COPY);
                    SetHighColor(color);
                    if (op.flags != 0) {
                        FillEllipse(rect);
                    } else {
                        SetPenSize((float)strokeWidth);
                        StrokeEllipse(rect);
                    }
                    break;
                }
                case RSF_DRAW_ROUND_RECT: {
                    BRect rect((float)op.x, (float)op.y,
                        (float)op.x + (float)op.w, (float)op.y + (float)op.h);
                    float radius = (float)std::max(0, op.radius);
                    SetDrawingMode(B_OP_COPY);
                    SetHighColor(color);
                    if (op.flags != 0) {
                        FillRoundRect(rect, radius, radius);
                    } else {
                        SetPenSize((float)strokeWidth);
                        StrokeRoundRect(rect, radius, radius);
                    }
                    break;
                }
                case RSF_DRAW_PUSH_CLIP: {
                    PushState();
                    if (op.w <= 0 || op.h <= 0)
                        ClipToRect(BRect(0, 0, 0, 0));
                    else
                        ClipToRect(BRect((float)op.x, (float)op.y,
                            (float)op.x + (float)op.w, (float)op.y + (float)op.h));
                    ++clipDepth;
                    break;
                }
                case RSF_DRAW_POP_CLIP:
                    if (clipDepth > 0) {
                        PopState();
                        --clipDepth;
                    }
                    break;
                case RSF_DRAW_SET_FONT: {
                    std::string family;
                    if (op.text_len > 0
                        && (uint64_t)op.text_off + (uint64_t)op.text_len
                            <= (uint64_t)fText.size()
                        && op.text_len <= (uint32_t)std::numeric_limits<int32_t>::max()) {
                        family.assign(fText.data() + op.text_off,
                            (size_t)op.text_len);
                    }
                    configure_font(currentFont, family.c_str(), op.font_size,
                        op.font_bold != 0, op.font_italic != 0,
                        op.font_underline != 0);
                    break;
                }
                case RSF_DRAW_TEXT: {
                    if (op.text_len > 0
                        && (uint64_t)op.text_off + (uint64_t)op.text_len
                            <= (uint64_t)fText.size()
                        && op.text_len <= (uint32_t)std::numeric_limits<int32_t>::max()) {
                        std::string text(fText.data() + op.text_off,
                            (size_t)op.text_len);
                        SetDrawingMode(B_OP_COPY);
                        SetFont(&currentFont);
                        SetHighColor(color);
                        DrawString(text.c_str(), BPoint((float)op.x,
                            (float)op.y));
                    }
                    break;
                }
                case RSF_DRAW_IMAGE: {
                    if (i < fBitmaps.size() && fBitmaps[i] != nullptr) {
                        SetDrawingMode(B_OP_ALPHA);
                        SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
                        DrawBitmap(fBitmaps[i], fBitmaps[i]->Bounds(),
                            BRect((float)op.x, (float)op.y,
                                (float)op.x + (float)op.w - 1.0f,
                                (float)op.y + (float)op.h - 1.0f));
                        SetDrawingMode(B_OP_COPY);
                    }
                    break;
                }
                default:
                    break;
            }
        }
        while (clipDepth > 0) {
            PopState();
            --clipDepth;
        }
    }

    void SendMouse(int32_t kind, BPoint where)
    {
        RsfHaikuEvent event{};
        event.kind = kind;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        int32_t buttons = 0;
        if (BWindow* w = Window()) {
            if (BMessage* msg = w->CurrentMessage())
                msg->FindInt32("buttons", &buttons);
        }
        event.button = mouse_button_code(buttons);
        event.flags = buttons;
        if (kind == RSF_EV_MOUSE_MOVE && Window() != nullptr) {
            // MouseMoved flags are set by the caller (transit).
        }
        enqueue_event(event);
    }

    void MouseDown(BPoint where) override
    {
        if (IsEnabled())
            MakeFocus(true);
        SendMouse(RSF_EV_MOUSE_DOWN, where);
    }

    void MouseUp(BPoint where) override
    {
        SendMouse(RSF_EV_MOUSE_UP, where);
    }

    void MouseMoved(BPoint where, uint32_t transit,
        const BMessage* drag) override
    {
        (void)drag;
        RsfHaikuEvent event{};
        event.kind = RSF_EV_MOUSE_MOVE;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        event.flags = (int32_t)transit;
        int32_t buttons = 0;
        if (BWindow* w = Window()) {
            if (BMessage* msg = w->CurrentMessage())
                msg->FindInt32("buttons", &buttons);
        }
        event.button = mouse_button_code(buttons);
        enqueue_event(event);
    }

    bool IsEnabled() const { return true; }

    void KeyDown(const char* bytes, int32_t numBytes) override
    {
        RsfHaikuEvent event{};
        const BMessage* msg = nullptr;
        if (BWindow* w = Window())
            msg = w->CurrentMessage();
        fill_key_event(event, fNode, fWindow, bytes, numBytes, msg);
        enqueue_event(event);
    }

    void MakeFocus(bool focused = true) override
    {
        bool was = fWasFocus;
        BView::MakeFocus(focused);
        fWasFocus = focused;
        if (focused != was) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_FOCUS;
            event.node = fNode;
            event.window = fWindow;
            event.focused = focused ? 1 : 0;
            enqueue_event(event);
        }
    }

    void MessageReceived(BMessage* message) override
    {
        if (message->what == B_MOUSE_WHEEL_CHANGED) {
            float dx = 0.0f, dy = 0.0f;
            if (message->FindFloat("be:wheel_delta_x", &dx) != B_OK)
                message->FindFloat("wheel_delta_x", &dx);
            if (message->FindFloat("be:wheel_delta_y", &dy) != B_OK)
                message->FindFloat("wheel_delta_y", &dy);
            BPoint where;
            uint32 buttons = 0;
            GetMouse(&where, &buttons, false);
            RsfHaikuEvent event{};
            event.kind = RSF_EV_MOUSE_WHEEL;
            event.node = fNode;
            event.window = fWindow;
            event.x = (int32_t)std::lround(where.x);
            event.y = (int32_t)std::lround(where.y);
            event.width = (int32_t)std::lround(dx);
            event.height = (int32_t)std::lround(dy);
            enqueue_event(event);
            return;
        }
        if (message->what == B_INPUT_METHOD_EVENT) {
            int32 op = -1;
            const char* text = nullptr;
            const char* commit = nullptr;
            if (message->FindInt32("op", &op) == B_OK) {
                if (message->FindString("commit", &commit) == B_OK
                    && commit != nullptr && commit[0] != '\0') {
                    RsfHaikuEvent event{};
                    event.kind = RSF_EV_IME_COMMIT;
                    event.node = fNode;
                    event.window = fWindow;
                    event.text_len = std::min<int32_t>(
                        (int32_t)std::strlen(commit), sizeof(event.text));
                    std::memcpy(event.text, commit, event.text_len);
                    enqueue_event(event);
                }
                if (op == B_INPUT_METHOD_CHANGED
                    || op == B_INPUT_METHOD_STOPPED) {
                    if (message->FindString("text", &text) != B_OK)
                        text = "";
                    fPreeditActive = op == B_INPUT_METHOD_CHANGED
                        && text != nullptr && text[0] != '\0';
                    if (op == B_INPUT_METHOD_STOPPED)
                        fPreeditActive = false;
                    RsfHaikuEvent event{};
                    event.kind = RSF_EV_IME_PREEDIT;
                    event.node = fNode;
                    event.window = fWindow;
                    if (op == B_INPUT_METHOD_CHANGED && text != nullptr) {
                        event.text_len = std::min<int32_t>(
                            (int32_t)std::strlen(text), sizeof(event.text));
                        std::memcpy(event.text, text, event.text_len);
                    }
                    enqueue_event(event);
                }
            }
            return;
        }
        BView::MessageReceived(message);
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (width != nullptr)
            *width = (float)std::max(1, fRequestedW);
        if (height != nullptr)
            *height = (float)std::max(1, fRequestedH);
    }
};

// ---------------------------------------------------------------------------
// Chrome: menu items, toolbar, tray fallback
// ---------------------------------------------------------------------------

class RsfActionMenuItem : public BMenuItem {
public:
    RsfActionMenuItem(const char* label, uint64_t root, uint64_t window,
        const std::string& action, int32_t checked, BBitmap* icon)
        : BMenuItem(label, new BMessage('rsma')),
          fRoot(root), fWindow(window), fAction(action), fIcon(icon),
          fCheckable(checked >= 0), fChecked(checked == 1)
    {
        if (fCheckable)
            SetMarked(fChecked);
    }

    ~RsfActionMenuItem() override
    {
        delete fIcon;
    }

    uint64_t fRoot;
    uint64_t fWindow;
    std::string fAction;
    BBitmap* fIcon;
    bool fCheckable;
    bool fChecked;

    void GetContentSize(float* width, float* height) override
    {
        BMenuItem::GetContentSize(width, height);
        if (fIcon != nullptr && width != nullptr)
            *width += 20.0f;
    }

    void DrawContent() override
    {
        if (fIcon == nullptr || !fIcon->IsValid()) {
            BMenuItem::DrawContent();
            return;
        }
        BMenu* menu = Menu();
        if (menu == nullptr) {
            BMenuItem::DrawContent();
            return;
        }
        BPoint loc = ContentLocation();
        bool selected = IsSelected();
        menu->SetDrawingMode(B_OP_ALPHA);
        menu->SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
        menu->DrawBitmap(fIcon, fIcon->Bounds(),
            BRect(loc.x, loc.y - 1.0f, loc.x + 15.0f, loc.y + 14.0f));
        menu->SetDrawingMode(B_OP_COPY);
        BFont font(*be_plain_font);
        menu->SetFont(&font);
        font_height fh{};
        font.GetHeight(&fh);
        rgb_color color = ui_color(selected ? B_MENU_SELECTED_ITEM_TEXT_COLOR
            : B_MENU_ITEM_TEXT_COLOR);
        menu->SetHighColor(color);
        menu->DrawString(Label(), BPoint(loc.x + 20.0f, loc.y + fh.ascent));
    }

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (fCheckable) {
            fChecked = !fChecked;
            SetMarked(fChecked);
            if (Menu() != nullptr)
                Menu()->Invalidate();
        }
        if (!fAction.empty()) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_MENU_ACTION;
            event.node = fRoot;
            event.window = fWindow;
            event.text_len = (int32_t)std::min<size_t>(fAction.size(),
                sizeof(event.text));
            std::memcpy(event.text, fAction.data(), (size_t)event.text_len);
            enqueue_event(event);
        }
        return B_OK;
    }

    void Activate()
    {
        Invoke(nullptr);
    }
};

class RsfToolButton : public BButton {
public:
    RsfToolButton(uint64_t root, uint64_t window, const std::string& action,
        bool checkable, bool checked, const char* label)
        : BButton(BRect(0, 0, 10, 10), "rsfusion-toolbutton",
              label != nullptr ? label : "", new BMessage('rsft'),
              B_FOLLOW_NONE, B_WILL_DRAW | B_NAVIGABLE
                  | B_FULL_UPDATE_ON_RESIZE),
          fRoot(root), fWindow(window), fAction(action),
          fCheckable(checkable), fIcon(nullptr)
    {
        if (checkable) {
            SetBehavior(B_TOGGLE_BEHAVIOR);
            SetValue(checked ? 1 : 0);
        }
    }

    ~RsfToolButton() override
    {
        delete fIcon;
    }

    uint64_t fRoot;
    uint64_t fWindow;
    std::string fAction;
    bool fCheckable;
    BBitmap* fIcon;

    void SetOwnedIcon(BBitmap* bitmap)
    {
        if (fIcon == bitmap)
            return;
        delete fIcon;
        fIcon = bitmap;
        if (fIcon != nullptr)
            SetIcon(fIcon);
    }

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (!fAction.empty()) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_MENU_ACTION;
            event.node = fRoot;
            event.window = fWindow;
            event.text_len = (int32_t)std::min<size_t>(fAction.size(),
                sizeof(event.text));
            std::memcpy(event.text, fAction.data(), (size_t)event.text_len);
            enqueue_event(event);
        }
        return B_OK;
    }
};

class RsfToolBarSeparator : public BView {
public:
    RsfToolBarSeparator(bool verticalBar)
        : BView(BRect(0, 0, 8, 8), "rsfusion-toolsep", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fVerticalBar(verticalBar)
    {
        SetViewColor(panel_bg());
    }

    bool fVerticalBar;

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        BRect bounds = Bounds();
        rgb_color color = control_border();
        color.alpha = 180;
        SetHighColor(color);
        SetPenSize(1.0f);
        if (fVerticalBar) {
            float y = (bounds.Height() - 16.0f) / 2.0f;
            StrokeLine(BPoint(bounds.left + 4.0f, y),
                BPoint(bounds.left + 4.0f, y + 16.0f));
        } else {
            float x = (bounds.Width() - 16.0f) / 2.0f;
            StrokeLine(BPoint(x, bounds.top + 4.0f),
                BPoint(x + 16.0f, bounds.top + 4.0f));
        }
    }

    void GetPreferredSize(float* width, float* height) override
    {
        if (fVerticalBar) {
            *width = 24.0f;
            *height = 8.0f;
        } else {
            *width = 8.0f;
            *height = 24.0f;
        }
    }
};

class RsfToolBarView : public BView {
public:
    RsfToolBarView(uint64_t window, uint64_t root, const char* label,
        const char* position, bool hidden, bool vertical)
        : BView(BRect(0, 0, 10, 10), "rsfusion-toolbar", B_FOLLOW_NONE,
              B_WILL_DRAW | B_FRAME_EVENTS),
          fWindow(window), fRoot(root), fLabel(label != nullptr ? label : ""),
          fPosition(position != nullptr ? position : "top"), fHidden(hidden),
          fVertical(vertical)
    {
        SetViewColor(panel_bg());
        if (!fLabel.empty())
            SetToolTip(fLabel.c_str());
    }

    uint64_t fWindow;
    uint64_t fRoot;
    std::string fLabel;
    std::string fPosition;
    bool fHidden;
    bool fVertical;
    std::vector<BView*> fItems;
    std::vector<bool> fSeparators;

    void AddItemView(BView* item, bool separator)
    {
        if (item == nullptr)
            return;
        AddChild(item);
        item->SetResizingMode(B_FOLLOW_NONE);
        fItems.push_back(item);
        fSeparators.push_back(separator);
        if (fHidden)
            rsf_set_view_shown(item, false);
        LayoutItems();
    }

    void SetHiddenState(bool hidden)
    {
        fHidden = hidden;
        rsf_set_view_shown(this, !hidden);
        for (BView* item : fItems) {
            if (item == nullptr)
                continue;
            rsf_set_view_shown(item, !hidden);
        }
        Invalidate();
    }

    void LayoutItems()
    {
        BRect bounds = Bounds();
        float w = std::max(1.0f, bounds.Width());
        float h = std::max(1.0f, bounds.Height());
        if (fVertical) {
            float y = 4.0f;
            for (size_t i = 0; i < fItems.size(); ++i) {
                BView* item = fItems[i];
                if (item == nullptr)
                    continue;
                float pw = 0.0f, ph = 0.0f;
                item->GetPreferredSize(&pw, &ph);
                if (fSeparators[i]) {
                    pw = std::max(8.0f, w - 8.0f);
                    ph = 8.0f;
                } else {
                    pw = std::max(pw, std::min(120.0f, w - 8.0f));
                    ph = std::max(24.0f, ph);
                }
                item->MoveTo(4.0f, y);
                item->ResizeTo(std::max(1.0f, pw), std::max(1.0f, ph));
                y += ph + 2.0f;
            }
        } else {
            float x = 4.0f;
            for (size_t i = 0; i < fItems.size(); ++i) {
                BView* item = fItems[i];
                if (item == nullptr)
                    continue;
                float pw = 0.0f, ph = 0.0f;
                item->GetPreferredSize(&pw, &ph);
                if (fSeparators[i]) {
                    pw = 8.0f;
                    ph = std::max(8.0f, h - 8.0f);
                } else {
                    pw = std::max(24.0f, pw);
                    ph = std::max(22.0f, std::min(ph, h - 6.0f));
                }
                item->MoveTo(x, 2.0f);
                item->ResizeTo(std::max(1.0f, pw), std::max(1.0f, ph));
                x += pw + 2.0f;
            }
        }
    }

    void FrameResized(float width, float height) override
    {
        (void)width;
        (void)height;
        LayoutItems();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        SetHighColor(panel_bg());
        FillRect(Bounds());
        rgb_color border = control_border();
        border.alpha = 180;
        SetHighColor(border);
        SetPenSize(1.0f);
        BRect bounds = Bounds();
        if (fVertical)
            StrokeLine(BPoint(bounds.right - 0.5f, 0.0f),
                BPoint(bounds.right - 0.5f, bounds.bottom));
        else
            StrokeLine(BPoint(0.0f, bounds.bottom - 0.5f),
                BPoint(bounds.right, bounds.bottom - 0.5f));
    }

    void GetPreferredSize(float* width, float* height) override
    {
        float sumW = 8.0f;
        float maxW = 40.0f;
        float sumH = 6.0f;
        float maxH = 26.0f;
        for (size_t i = 0; i < fItems.size(); ++i) {
            BView* item = fItems[i];
            if (item == nullptr)
                continue;
            float pw = 0.0f, ph = 0.0f;
            item->GetPreferredSize(&pw, &ph);
            if (fSeparators[i]) {
                pw = 8.0f;
                ph = 24.0f;
            }
            sumW += pw + 2.0f;
            maxW = std::max(maxW, pw + 8.0f);
            sumH += ph + 2.0f;
            maxH = std::max(maxH, ph + 6.0f);
        }
        if (fVertical) {
            *width = maxW;
            *height = sumH;
        } else {
            *width = sumW;
            *height = maxH;
        }
    }
};

class RsfTrayView : public BView {
public:
    struct TrayItem {
        bool separator = false;
        std::string label;
        std::string action;
        int32_t checked = -1;
        std::string shortcut;
        BBitmap* icon = nullptr;
    };

    RsfTrayView(uint64_t root, uint64_t window, BBitmap* icon,
        bool iconFromWindow)
        : BView(BRect(0, 0, 39, 39), "rsfusion-tray", B_FOLLOW_NONE,
              B_WILL_DRAW),
          fRoot(root), fWindow(window), fIcon(icon),
          fIconFromWindow(iconFromWindow)
    {
        SetViewColor(panel_bg());
    }

    ~RsfTrayView() override
    {
        delete fIcon;
        for (TrayItem& item : fItems)
            delete item.icon;
    }

    uint64_t fRoot;
    uint64_t fWindow;
    BBitmap* fIcon;
    bool fIconFromWindow = false;
    std::vector<TrayItem> fItems;

    void SetWindowFallbackIcon(BBitmap* bitmap)
    {
        if (!fIconFromWindow)
            return;
        delete fIcon;
        fIcon = bitmap;
        Invalidate();
    }

    void Draw(BRect updateRect) override
    {
        (void)updateRect;
        SetDrawingMode(B_OP_COPY);
        BRect bounds = Bounds();
        SetHighColor(panel_bg());
        FillRect(bounds);
        SetHighColor(control_border());
        SetPenSize(1.0f);
        StrokeRect(BRect(0.5f, 0.5f, bounds.right - 0.5f,
            bounds.bottom - 0.5f));
        if (fIcon != nullptr && fIcon->IsValid()) {
            SetDrawingMode(B_OP_ALPHA);
            SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
            float size = 24.0f;
            float x = (bounds.Width() - size) / 2.0f;
            float y = (bounds.Height() - size) / 2.0f;
            DrawBitmap(fIcon, fIcon->Bounds(),
                BRect(x, y, x + size - 1.0f, y + size - 1.0f));
            SetDrawingMode(B_OP_COPY);
        } else {
            SetHighColor(highlight_color());
            FillEllipse(BRect(10, 10, 29, 29));
        }
    }

    void MouseDown(BPoint where) override
    {
        (void)where;
        if (fItems.empty())
            return;
        BPopUpMenu* menu = new BPopUpMenu("rsfusion-tray-menu", false, false);
        std::vector<RsfActionMenuItem*> actionItems;
        for (TrayItem& item : fItems) {
            if (item.separator) {
                menu->AddSeparatorItem();
                continue;
            }
            BBitmap* icon = item.icon;
            item.icon = nullptr;
            RsfActionMenuItem* menuItem = new RsfActionMenuItem(
                item.label.c_str(), fRoot, fWindow, item.action, item.checked,
                icon);
            if (!item.shortcut.empty()) {
                int32_t key = 0, cp = 0;
                uint32_t mods = 0;
                char displayChar = 0;
                uint32_t displayMods = 0;
                if (rsf_parse_shortcut_text(item.shortcut.c_str(), key, cp,
                        mods, displayChar, displayMods)
                    && displayChar != 0) {
                    menuItem->SetShortcut(displayChar, displayMods);
                }
            }
            menu->AddItem(menuItem);
            actionItems.push_back(menuItem);
        }
        BPoint screenPoint;
        uint32 buttons = 0;
        GetMouse(&screenPoint, &buttons, false);
        ConvertToScreen(&screenPoint);
        BMenuItem* selected = menu->Go(screenPoint, false, false);
        if (selected != nullptr) {
            if (RsfActionMenuItem* action
                = dynamic_cast<RsfActionMenuItem*>(selected)) {
                action->Activate();
            }
        }
        delete menu;
    }
};

class RsfTrayWindow : public BWindow {
public:
    RsfTrayWindow(uint64_t root, uint64_t window, BBitmap* icon,
        bool iconFromWindow, const char* tooltip)
        : BWindow(BRect(1000, 40, 1039, 79), "Rsfusion tray",
              B_NO_BORDER_WINDOW_LOOK, B_FLOATING_ALL_WINDOW_FEEL,
              B_NOT_MOVABLE | B_NOT_RESIZABLE | B_NOT_CLOSABLE
                  | B_NOT_ZOOMABLE | B_NOT_MINIMIZABLE | B_AVOID_FOCUS),
          fRoot(root), fWindow(window)
    {
        fView = new RsfTrayView(root, window, icon, iconFromWindow);
        AddChild(fView);
        if (tooltip != nullptr && tooltip[0] != '\0') {
            fView->SetToolTip(tooltip);
            SetTitle(tooltip);
        }
        BScreen screen;
        if (screen.IsValid()) {
            BRect frame = screen.Frame();
            MoveTo(std::max(0.0f, frame.right - 52.0f),
                std::max(0.0f, frame.top + 48.0f));
        }
    }

    uint64_t fRoot;
    uint64_t fWindow;
    RsfTrayView* fView;
    bool fShown = false;
};

static RsfTrayWindow* g_tray_window = nullptr;

static void destroy_window_pointer(RsfTrayWindow* window)
{
    if (window == nullptr)
        return;
    if (!window->fShown) {
        delete window;
        return;
    }
    if (window->LockWithTimeout(3000000) != B_OK)
        return; // never call unlocked Quit on timeout; leak safely
    window->Quit();
}

// ---------------------------------------------------------------------------
// Window / content view
// ---------------------------------------------------------------------------

class RsfContentView : public BView {
public:
    RsfContentView(BRect frame, uint64_t windowHandle, uint64_t nodeKey)
        : BView(frame, "rsfusion-content", B_FOLLOW_ALL,
              B_WILL_DRAW | B_NAVIGABLE | B_FULL_UPDATE_ON_RESIZE),
          fWindow(windowHandle), fNode(nodeKey)
    {
        rgb_color bg = panel_bg();
        SetViewColor(bg);
        SetLowColor(bg);
        SetHighColor(panel_fg());
    }

    uint64_t fWindow;
    uint64_t fNode;

    void MouseDown(BPoint where) override
    {
        MakeFocus(true);
        RsfHaikuEvent event{};
        event.kind = RSF_EV_MOUSE_DOWN;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        int32_t buttons = 0;
        if (BWindow* w = Window()) {
            if (BMessage* msg = w->CurrentMessage())
                msg->FindInt32("buttons", &buttons);
        }
        event.button = mouse_button_code(buttons);
        event.flags = buttons;
        enqueue_event(event);
    }

    void MouseUp(BPoint where) override
    {
        RsfHaikuEvent event{};
        event.kind = RSF_EV_MOUSE_UP;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        enqueue_event(event);
    }

    void MouseMoved(BPoint where, uint32_t transit,
        const BMessage* drag) override
    {
        (void)drag;
        RsfHaikuEvent event{};
        event.kind = RSF_EV_MOUSE_MOVE;
        event.node = fNode;
        event.window = fWindow;
        event.x = (int32_t)std::lround(where.x);
        event.y = (int32_t)std::lround(where.y);
        event.flags = (int32_t)transit;
        enqueue_event(event);
    }

    void KeyDown(const char* bytes, int32_t numBytes) override
    {
        RsfHaikuEvent event{};
        const BMessage* msg = nullptr;
        if (BWindow* w = Window())
            msg = w->CurrentMessage();
        fill_key_event(event, fNode, fWindow, bytes, numBytes, msg);
        enqueue_event(event);
    }
};

static bool rsf_screen_frame_for_window(BWindow* window, BRect& frame)
{
    if (window == nullptr)
        return false;
    BScreen screen(window);
    if (!screen.IsValid()) {
        BScreen fallback;
        if (!fallback.IsValid())
            return false;
        frame = fallback.Frame();
        return true;
    }
    frame = screen.Frame();
    return true;
}

static void rsf_window_decor_insets(BWindow* window, float& left,
    float& top, float& right, float& bottom)
{
    left = top = right = bottom = 0.0f;
    if (window == nullptr)
        return;
    BRect frame = window->Frame();
    BRect decor = window->DecoratorFrame();
    left = std::max(0.0f, frame.left - decor.left);
    top = std::max(0.0f, frame.top - decor.top);
    right = std::max(0.0f, decor.right - frame.right);
    bottom = std::max(0.0f, decor.bottom - frame.bottom);
}

// Clamp a requested BWindow content size so the decorated outer frame fits
// inside the screen's usable frame. BWindow::ResizeTo takes the content size
// (what BWindow::Frame() reports), while the decorator adds the title tab and
// borders around it.
static void rsf_clamp_window_outer_size(BWindow* window, int32_t& width,
    int32_t& height)
{
    BRect screenFrame;
    if (!rsf_screen_frame_for_window(window, screenFrame))
        return;
    float left = 0.0f, top = 0.0f, right = 0.0f, bottom = 0.0f;
    rsf_window_decor_insets(window, left, top, right, bottom);
    float maxWidth = screenFrame.Width() - left - right;
    float maxHeight = screenFrame.Height() - top - bottom;
    int32_t maxW = std::max(1, (int32_t)std::floor(std::max(1.0f, maxWidth)));
    int32_t maxH = std::max(1, (int32_t)std::floor(std::max(1.0f, maxHeight)));
    width = std::clamp(std::max(1, width), 1, maxW);
    height = std::clamp(std::max(1, height), 1, maxH);
}

static void rsf_clamp_window_position(BWindow* window)
{
    if (window == nullptr)
        return;
    BRect screenFrame;
    if (!rsf_screen_frame_for_window(window, screenFrame))
        return;
    float left = 0.0f, top = 0.0f, right = 0.0f, bottom = 0.0f;
    rsf_window_decor_insets(window, left, top, right, bottom);
    BRect frame = window->Frame();
    float minX = screenFrame.left + left;
    float minY = screenFrame.top + top;
    float maxX = screenFrame.right - right - frame.Width();
    float maxY = screenFrame.bottom - bottom - frame.Height();
    float x = frame.left;
    float y = frame.top;
    x = maxX < minX ? minX : std::clamp(x, minX, maxX);
    y = maxY < minY ? minY : std::clamp(y, minY, maxY);
    if (x != frame.left || y != frame.top)
        window->MoveTo(x, y);
}

class RsfWindow : public BWindow {
public:
    RsfWindow(BRect frame, const char* title, window_look look,
        window_feel feel, uint32_t flags, bool isMain, uint64_t nodeKey)
        : BWindow(frame, title, look, feel, flags),
          fNode(nodeKey),
          fContent(nullptr),
          fShown(false),
          fVisible(false),
          fMain(isMain),
          fMenuBar(nullptr),
          fDesiredContentW((int32_t)std::lround(frame.Width())),
          fDesiredContentH((int32_t)std::lround(frame.Height()))
    {
        uint64_t handle = window_handle_of(this);
        fContent = new RsfContentView(Bounds(), handle, nodeKey);
        AddChild(fContent);
    }

    uint64_t fNode;
    RsfContentView* fContent;
    bool fShown;
    bool fVisible;
    bool fMain;
    RsfWindow* fModalParent = nullptr;
    BButton* fDefaultButton = nullptr;
    BMenuBar* fMenuBar;
    std::vector<RsfToolBarView*> fToolbars;
    int32_t fDesiredContentW;
    int32_t fDesiredContentH;

    uint64_t Handle() const
    {
        return window_handle_of(this);
    }

    void ChromeMetrics(int32_t& sideW, int32_t& sideH, int32_t& barsW,
        int32_t& barsH)
    {
        sideW = 0;
        sideH = 0;
        barsW = 0;
        barsH = 0;
        if (fMenuBar != nullptr) {
            float pw = 0.0f, ph = 0.0f;
            fMenuBar->GetPreferredSize(&pw, &ph);
            if (ph <= 0.0f)
                ph = 20.0f;
            barsH += (int32_t)std::ceil(ph);
            barsW = std::max(barsW, (int32_t)std::ceil(pw));
        }
        for (RsfToolBarView* toolbar : fToolbars) {
            if (toolbar == nullptr || toolbar->fHidden)
                continue;
            float pw = 0.0f, ph = 0.0f;
            toolbar->GetPreferredSize(&pw, &ph);
            if (toolbar->fPosition == "left" || toolbar->fPosition == "right") {
                sideW += (int32_t)std::ceil(std::max(24.0f, pw));
                sideH = std::max(sideH,
                    (int32_t)std::ceil(std::max(26.0f, ph)));
            } else {
                barsH += (int32_t)std::ceil(std::max(26.0f, ph));
                barsW = std::max(barsW, (int32_t)std::ceil(pw));
            }
        }
    }

    void ChromeOuterSize(int32_t contentW, int32_t contentH, int32_t& outerW,
        int32_t& outerH)
    {
        int32_t sideW = 0, sideH = 0, barsW = 0, barsH = 0;
        ChromeMetrics(sideW, sideH, barsW, barsH);
        outerW = std::max(std::max(1, contentW) + sideW, std::max(1, barsW));
        outerH = barsH + std::max(std::max(1, contentH), sideH);
    }

    void UpdateChromeMetrics(int32_t& extraW, int32_t& extraH)
    {
        extraW = 0;
        extraH = 0;
        int32_t sideW = 0, sideH = 0, barsW = 0, barsH = 0;
        ChromeMetrics(sideW, sideH, barsW, barsH);
        extraW = std::max(sideW, barsW);
        extraH = barsH + sideH;
    }

    void RelayoutChrome()
    {
        if (fContent == nullptr)
            return;
        BRect bounds = Bounds();
        float width = std::max(1.0f, bounds.Width());
        float height = std::max(1.0f, bounds.Height());
        float menuH = 0.0f;
        if (fMenuBar != nullptr) {
            float pw = 0.0f, ph = 0.0f;
            fMenuBar->GetPreferredSize(&pw, &ph);
            if (ph <= 0.0f)
                ph = 20.0f;
            menuH = std::ceil(ph);
            fMenuBar->MoveTo(0.0f, 0.0f);
            fMenuBar->ResizeTo(width, menuH);
        }
        float topY = menuH;
        float bottomY = height;
        for (RsfToolBarView* toolbar : fToolbars) {
            if (toolbar == nullptr || toolbar->fHidden)
                continue;
            if (toolbar->fPosition != "top" && toolbar->fPosition != "bottom")
                continue;
            float pw = 0.0f, ph = 0.0f;
            toolbar->GetPreferredSize(&pw, &ph);
            float thickness = std::ceil(std::max(26.0f, ph));
            if (toolbar->fPosition == "bottom") {
                bottomY -= thickness;
                toolbar->MoveTo(0.0f, bottomY);
                toolbar->ResizeTo(width, thickness);
            } else {
                toolbar->MoveTo(0.0f, topY);
                toolbar->ResizeTo(width, thickness);
                topY += thickness;
            }
        }
        float leftX = 0.0f;
        float rightX = width;
        for (RsfToolBarView* toolbar : fToolbars) {
            if (toolbar == nullptr || toolbar->fHidden)
                continue;
            if (toolbar->fPosition != "left" && toolbar->fPosition != "right")
                continue;
            float pw = 0.0f, ph = 0.0f;
            toolbar->GetPreferredSize(&pw, &ph);
            float thickness = std::ceil(std::max(24.0f, pw));
            float barH = std::max(1.0f, bottomY - topY);
            if (toolbar->fPosition == "left") {
                toolbar->MoveTo(leftX, topY);
                toolbar->ResizeTo(thickness, barH);
                leftX += thickness;
            } else {
                rightX -= thickness;
                toolbar->MoveTo(rightX, topY);
                toolbar->ResizeTo(thickness, barH);
            }
        }
        fContent->MoveTo(leftX, topY);
        fContent->ResizeTo(std::max(1.0f, rightX - leftX),
            std::max(1.0f, bottomY - topY));
    }

    void ResizeForContent(int32_t width, int32_t height)
    {
        fDesiredContentW = std::max(1, width);
        fDesiredContentH = std::max(1, height);
        int32_t outerW = 0, outerH = 0;
        ChromeOuterSize(fDesiredContentW, fDesiredContentH, outerW, outerH);
        rsf_clamp_window_outer_size(this, outerW, outerH);
        ResizeTo((float)std::max(1, outerW), (float)std::max(1, outerH));
        RelayoutChrome();
        if (fShown)
            rsf_clamp_window_position(this);
    }

    void InstallMenuBar(BMenuBar* bar)
    {
        if (fMenuBar != nullptr) {
            if (fMenuBar->Parent() != nullptr)
                fMenuBar->RemoveSelf();
            delete fMenuBar;
        }
        fMenuBar = bar;
        if (fMenuBar != nullptr) {
            fMenuBar->SetResizingMode(B_FOLLOW_NONE);
            AddChild(fMenuBar);
            SetKeyMenuBar(fMenuBar);
        }
        RelayoutChrome();
        ResizeForContent(fDesiredContentW, fDesiredContentH);
        if (fContent != nullptr)
            fContent->Invalidate();
    }

    void AttachToolbar(RsfToolBarView* toolbar)
    {
        if (toolbar == nullptr)
            return;
        toolbar->SetResizingMode(B_FOLLOW_NONE);
        AddChild(toolbar);
        fToolbars.push_back(toolbar);
        if (toolbar->fHidden)
            toolbar->SetHiddenState(true);
        RelayoutChrome();
        ResizeForContent(fDesiredContentW, fDesiredContentH);
        if (fContent != nullptr)
            fContent->Invalidate();
    }

    void FrameResized(float newWidth, float newHeight) override
    {
        BWindow::FrameResized(newWidth, newHeight);
        RelayoutChrome();
        RsfHaikuEvent event{};
        event.kind = RSF_EV_WINDOW_RESIZED;
        event.node = fNode;
        event.window = window_handle_of(this);
        if (fContent != nullptr) {
            BRect contentBounds = fContent->Bounds();
            event.width = (int32_t)std::lround(contentBounds.Width());
            event.height = (int32_t)std::lround(contentBounds.Height());
        } else {
            BRect bounds = Bounds();
            event.width = (int32_t)std::lround(bounds.Width());
            event.height = (int32_t)std::lround(bounds.Height());
        }
        enqueue_event(event);
    }

    void DispatchMessage(BMessage* message, BHandler* handler) override
    {
        if (message != nullptr && message->what == B_KEY_DOWN
            && rsf_window_handle_key_message(this, message)) {
            return;
        }
        BWindow::DispatchMessage(message, handler);
    }

    bool QuitRequested() override
    {
        RsfHaikuEvent event{};
        event.kind = RSF_EV_WINDOW_CLOSE;
        event.node = fNode;
        event.window = window_handle_of(this);
        enqueue_event(event);
        return false;
    }
};

// Resolve the normal top-level ancestor a modal window can legally be added
// to. Haiku's BWindow::AddToSubset only accepts a B_NORMAL_WINDOW_FEEL parent,
// so a dialog opened from another dialog must target the root window (or fall
// back to B_MODAL_APP_WINDOW_FEEL).
static RsfWindow* rsf_modal_base_for(RsfWindow* parent)
{
    RsfWindow* current = parent;
    for (int guard = 0; current != nullptr && guard < 64; ++guard) {
        if (current->Feel() == B_NORMAL_WINDOW_FEEL)
            return current;
        RsfWindow* next = current->fModalParent;
        if (next == nullptr || next == current)
            break;
        current = next;
    }
    return nullptr;
}

static void rsf_bind_modal_window(BWindow* child, RsfWindow* parent)
{
    if (child == nullptr)
        return;
    RsfWindow* base = rsf_modal_base_for(parent);
    if (base != nullptr) {
        status_t feel = child->SetFeel(B_MODAL_SUBSET_WINDOW_FEEL);
        if (feel == B_OK && child->AddToSubset(base) == B_OK)
            return;
    }
    child->SetFeel(B_MODAL_APP_WINDOW_FEEL);
}

static void rsf_center_modal_window(BWindow* child, RsfWindow* parent,
    bool centerOnScreenIfNoParent)
{
    if (child == nullptr)
        return;
    BRect frame(0, 0, 0, 0);
    bool haveFrame = false;
    if (parent != nullptr) {
        if (parent->LockWithTimeout(1000000) == B_OK) {
            frame = parent->Frame();
            parent->Unlock();
            haveFrame = true;
        }
    }
    if (!haveFrame && parent != nullptr) {
        // Fall back to a normal ancestor if the immediate modal parent is busy.
        if (RsfWindow* base = rsf_modal_base_for(parent)) {
            if (base->LockWithTimeout(1000000) == B_OK) {
                frame = base->Frame();
                base->Unlock();
                haveFrame = true;
            }
        }
    }
    if (haveFrame) {
        BRect childFrame = child->Frame();
        float x = frame.left + (frame.Width() - childFrame.Width()) / 2.0f;
        float y = frame.top + (frame.Height() - childFrame.Height()) / 2.0f;
        // CenterIn aligns to the parent's left/top when the child is wider or
        // taller than the parent; keep it truly centered instead.
        child->MoveTo(std::floor(x + 0.5f), std::floor(y + 0.5f));
    } else if (parent == nullptr && centerOnScreenIfNoParent) {
        child->CenterOnScreen();
    }
    rsf_clamp_window_position(child);
}

static std::string rsf_lower(const std::string& value)
{
    std::string out = value;
    for (char& c : out)
        c = (char)std::tolower((unsigned char)c);
    return out;
}

static uint32_t rsf_utf8_first_codepoint(const std::string& text)
{
    if (text.empty())
        return 0;
    const unsigned char* bytes = (const unsigned char*)text.data();
    unsigned char first = bytes[0];
    if ((first & 0x80) == 0)
        return first;
    int len = 1;
    uint32_t cp = first;
    if ((first & 0xe0) == 0xc0) {
        len = 2;
        cp = first & 0x1f;
    } else if ((first & 0xf0) == 0xe0) {
        len = 3;
        cp = first & 0x0f;
    } else if ((first & 0xf8) == 0xf0) {
        len = 4;
        cp = first & 0x07;
    }
    for (int i = 1; i < len && i < (int)text.size(); ++i)
        cp = (cp << 6) | (bytes[i] & 0x3f);
    return cp;
}

static bool rsf_parse_key_name(const std::string& raw, int32_t& key,
    int32_t& codepoint)
{
    std::string name = raw;
    if (name == "Space" || name == "space") {
        key = RSF_KEY_CHAR;
        codepoint = ' ';
        return true;
    }
    if (name == "Plus") {
        key = RSF_KEY_CHAR;
        codepoint = '+';
        return true;
    }
    struct NamedKey {
        const char* name;
        int32_t code;
    };
    static const NamedKey named[] = {
        { "Delete", RSF_KEY_DELETE }, { "Escape", RSF_KEY_ESCAPE },
        { "Esc", RSF_KEY_ESCAPE }, { "Enter", RSF_KEY_ENTER },
        { "Return", RSF_KEY_ENTER }, { "Tab", RSF_KEY_TAB },
        { "Backspace", RSF_KEY_BACKSPACE }, { "Insert", RSF_KEY_INSERT },
        { "Home", RSF_KEY_HOME }, { "End", RSF_KEY_END },
        { "PageUp", RSF_KEY_PAGEUP }, { "PgUp", RSF_KEY_PAGEUP },
        { "PageDown", RSF_KEY_PAGEDOWN }, { "PgDown", RSF_KEY_PAGEDOWN },
        { "Left", RSF_KEY_LEFT }, { "Right", RSF_KEY_RIGHT },
        { "Up", RSF_KEY_UP }, { "Down", RSF_KEY_DOWN },
        { "F1", RSF_KEY_F1 }, { "F2", RSF_KEY_F2 }, { "F3", RSF_KEY_F3 },
        { "F4", RSF_KEY_F4 }, { "F5", RSF_KEY_F5 }, { "F6", RSF_KEY_F6 },
        { "F7", RSF_KEY_F7 }, { "F8", RSF_KEY_F8 }, { "F9", RSF_KEY_F9 },
        { "F10", RSF_KEY_F10 }, { "F11", RSF_KEY_F11 },
        { "F12", RSF_KEY_F12 }
    };
    for (const auto& entry : named) {
        if (name == entry.name) {
            key = entry.code;
            codepoint = 0;
            return true;
        }
    }
    if (name.size() >= 1) {
        key = RSF_KEY_CHAR;
        codepoint = (int32_t)rsf_utf8_first_codepoint(name);
        return codepoint != 0;
    }
    return false;
}

static bool rsf_parse_shortcut_text(const char* text, int32_t& key,
    int32_t& codepoint, uint32_t& mods, char& displayChar,
    uint32_t& displayMods)
{
    key = 0;
    codepoint = 0;
    mods = 0;
    displayChar = 0;
    displayMods = 0;
    if (text == nullptr)
        return false;
    std::string spec = grid_trim(text);
    if (spec.empty())
        return false;
    std::vector<std::string> parts;
    size_t pos = 0;
    while (pos <= spec.size()) {
        size_t plus = spec.find('+', pos);
        if (plus == std::string::npos) {
            parts.push_back(spec.substr(pos));
            break;
        }
        parts.push_back(spec.substr(pos, plus - pos));
        pos = plus + 1;
        if (pos == spec.size()) {
            parts.push_back("+");
            break;
        }
    }
    if (parts.empty())
        return false;
    std::string keyText = parts.back();
    parts.pop_back();
    if (keyText.empty() && !parts.empty()) {
        keyText = "+";
    }
    if (keyText.empty())
        return false;
    uint32_t matchMods = 0;
    for (const std::string& part : parts) {
        std::string m = rsf_lower(grid_trim(part));
        if (m == "ctrl" || m == "control") {
            matchMods |= 1;
            displayMods |= B_CONTROL_KEY;
        } else if (m == "shift") {
            matchMods |= 2;
            displayMods |= B_SHIFT_KEY;
        } else if (m == "alt" || m == "option") {
            matchMods |= 4;
            displayMods |= B_OPTION_KEY;
        } else if (m == "meta" || m == "super" || m == "cmd"
            || m == "command" || m == "hyper" || m == "mod4") {
            matchMods |= 8;
            displayMods |= B_COMMAND_KEY;
        } else if (!m.empty()) {
            return false;
        }
    }
    if (!rsf_parse_key_name(keyText, key, codepoint))
        return false;
    if (key == RSF_KEY_CHAR && codepoint > 0 && codepoint < 128) {
        char c = (char)codepoint;
        if (!std::isalpha((unsigned char)c) || false) {
            displayChar = c;
        } else {
            displayChar = (char)std::toupper((unsigned char)c);
        }
    }
    if (key != RSF_KEY_CHAR)
        displayChar = 0;
    mods = matchMods;
    return true;
}

static bool rsf_decode_key_message(const BMessage* message, int32_t& key,
    int32_t& codepoint)
{
    key = RSF_KEY_CHAR;
    codepoint = 0;
    if (message == nullptr)
        return false;
    const char* bytes = nullptr;
    if (message->FindString("bytes", &bytes) != B_OK || bytes == nullptr)
        return false;
    int32_t len = (int32_t)std::strlen(bytes);
    if (len <= 0)
        return false;
    const unsigned char first = (unsigned char)bytes[0];
    // Control-modified letters produce control bytes in "bytes" (Ctrl+K is
    // 0x0b, which otherwise looks like Page Up). "raw_char" carries the
    // unmodified keymap character, so prefer it for control/option/meta
    // combinations and for control bytes that are really letters.
    int32_t rawChar = -1;
    int32_t rawMods = 0;
    message->FindInt32("modifiers", &rawMods);
    bool hasRaw = message->FindInt32("raw_char", &rawChar) == B_OK;
    bool ctrlMod = (rawMods & B_CONTROL_KEY) != 0;
    bool altMod = (rawMods & B_OPTION_KEY) != 0;
    bool metaMod = (rawMods & (B_COMMAND_KEY | B_MENU_KEY)) != 0;
    if (hasRaw && rawChar >= 0x20 && rawChar < 0x7f
        && (first < 0x20 || ctrlMod || altMod || metaMod)) {
        key = RSF_KEY_CHAR;
        codepoint = rawChar;
        return true;
    }
    switch (first) {
        case B_BACKSPACE: key = RSF_KEY_BACKSPACE; return true;
        case B_TAB: key = RSF_KEY_TAB; return true;
        case B_RETURN: key = RSF_KEY_ENTER; return true;
        case '\r': key = RSF_KEY_ENTER; return true;
        case B_ESCAPE: key = RSF_KEY_ESCAPE; return true;
        case B_DELETE: key = RSF_KEY_DELETE; return true;
        case B_HOME: key = RSF_KEY_HOME; return true;
        case B_END: key = RSF_KEY_END; return true;
        case B_INSERT: key = RSF_KEY_INSERT; return true;
        case B_PAGE_UP: key = RSF_KEY_PAGEUP; return true;
        case B_PAGE_DOWN: key = RSF_KEY_PAGEDOWN; return true;
        case B_LEFT_ARROW: key = RSF_KEY_LEFT; return true;
        case B_RIGHT_ARROW: key = RSF_KEY_RIGHT; return true;
        case B_UP_ARROW: key = RSF_KEY_UP; return true;
        case B_DOWN_ARROW: key = RSF_KEY_DOWN; return true;
        case B_FUNCTION_KEY:
            if (len >= 2) {
                int f = (int)(unsigned char)bytes[1] - (int)B_F1_KEY;
                if (f >= 0 && f <= 11) {
                    key = RSF_KEY_F1 + f;
                    return true;
                }
            }
            return false;
        default:
            break;
    }
    if (first < 0x20)
        return false;
    std::string text(bytes, (size_t)len);
    codepoint = (int32_t)rsf_utf8_first_codepoint(text);
    if (codepoint == 0)
        return false;
    key = RSF_KEY_CHAR;
    return true;
}

static void rsf_copy_action_to_event(RsfHaikuEvent& event,
    const std::string& action)
{
    event.text_len = (int32_t)std::min<size_t>(action.size(),
        sizeof(event.text));
    if (event.text_len > 0)
        std::memcpy(event.text, action.data(), (size_t)event.text_len);
}

static bool rsf_shortcut_matches(const RsfShortcutSpec& spec, int32_t key,
    int32_t codepoint, bool ctrl, bool shift, bool alt, bool meta)
{
    bool specCtrl = (spec.mods & 1) != 0;
    bool specShift = (spec.mods & 2) != 0;
    bool specAlt = (spec.mods & 4) != 0;
    bool specMeta = (spec.mods & 8) != 0;
    if (specCtrl != ctrl || specShift != shift || specAlt != alt
        || specMeta != meta)
        return false;
    if (spec.key != key)
        return false;
    if (key == RSF_KEY_CHAR) {
        char32_t a = (char32_t)spec.codepoint;
        char32_t b = (char32_t)codepoint;
        if (a == b)
            return true;
        if (a < 128 && b < 128)
            return std::tolower((int)a) == std::tolower((int)b);
        return false;
    }
    return true;
}

static bool rsf_chrome_matches(const RsfChromeAccel& spec, int32_t key,
    int32_t codepoint, bool ctrl, bool shift, bool alt, bool meta)
{
    RsfShortcutSpec tmp;
    tmp.key = spec.key;
    tmp.codepoint = spec.codepoint;
    tmp.mods = spec.mods;
    return rsf_shortcut_matches(tmp, key, codepoint, ctrl, shift, alt, meta);
}

static void rsf_chrome_add_accel(uint64_t window, int32_t key,
    int32_t codepoint, uint32_t mods, uint64_t target,
    const std::string& action)
{
    std::lock_guard<std::mutex> lock(g_shortcut_mutex);
    auto& list = g_chrome_accels[window];
    for (const RsfChromeAccel& existing : list) {
        if (existing.key == key && existing.codepoint == codepoint
            && existing.mods == mods)
            return;
    }
    RsfChromeAccel entry;
    entry.key = key;
    entry.codepoint = codepoint;
    entry.mods = mods;
    entry.target = target;
    entry.action = action;
    list.push_back(entry);
}

static bool rsf_key_is_plain_char(int32_t key, bool ctrl, bool alt, bool meta)
{
    return key == RSF_KEY_CHAR && !ctrl && !alt && !meta;
}

static bool rsf_view_is_editable(BView* view)
{
    if (view == nullptr)
        return false;
    for (BView* current = view; current != nullptr;
         current = current->Parent()) {
        if (BTextView* text = dynamic_cast<BTextView*>(current)) {
            if (text->IsEditable())
                return true;
        }
        if (dynamic_cast<RsfCanvasView*>(current) != nullptr)
            break;
    }
    return false;
}

bool rsf_window_handle_key_message(RsfWindow* window, BMessage* message)
{
    if (window == nullptr || message == nullptr)
        return false;
    int32_t key = 0, codepoint = 0;
    if (!rsf_decode_key_message(message, key, codepoint))
        return false;
    int32_t rawMods = 0;
    if (message->FindInt32("modifiers", &rawMods) != B_OK)
        rawMods = (int32_t)::modifiers();
    bool ctrl = (rawMods & B_CONTROL_KEY) != 0;
    bool shift = (rawMods & B_SHIFT_KEY) != 0;
    bool alt = (rawMods & B_OPTION_KEY) != 0;
    bool meta = (rawMods & (B_COMMAND_KEY | B_MENU_KEY)) != 0;
    BView* focus = window->CurrentFocus();
    if (focus == nullptr)
        focus = window->fContent;
    if (RsfCanvasView* canvas = dynamic_cast<RsfCanvasView*>(focus)) {
        if (canvas->fPreeditActive)
            return false;
    }
    bool editable = rsf_view_is_editable(focus);
    if (editable && rsf_key_is_plain_char(key, ctrl, alt, meta))
        return false;

    RsfHaikuEvent matched{};
    bool hasMatch = false;
    {
        std::lock_guard<std::mutex> lock(g_shortcut_mutex);
        // 1. Widget-scoped shortcuts on the focused ancestor chain.
        for (BView* view = focus; view != nullptr && !hasMatch;
             view = view->Parent()) {
            auto found = g_view_nodes.find(view);
            if (found == g_view_nodes.end())
                continue;
            auto shortcuts = g_widget_shortcuts.find(found->second);
            if (shortcuts == g_widget_shortcuts.end())
                continue;
            for (const RsfShortcutSpec& spec : shortcuts->second) {
                if (rsf_shortcut_matches(spec, key, codepoint, ctrl, shift,
                        alt, meta)) {
                    matched.kind = RSF_EV_SHORTCUT;
                    matched.node = found->second;
                    matched.window = window->Handle();
                    rsf_copy_action_to_event(matched, spec.action);
                    hasMatch = true;
                    break;
                }
            }
        }
        // 2. Window-scoped shortcuts.
        if (!hasMatch) {
            auto windowShortcuts = g_window_shortcuts.find(window->Handle());
            if (windowShortcuts != g_window_shortcuts.end()) {
                for (const RsfShortcutSpec& spec : windowShortcuts->second) {
                    if (rsf_shortcut_matches(spec, key, codepoint, ctrl, shift,
                            alt, meta)) {
                        matched.kind = RSF_EV_SHORTCUT;
                        matched.node = spec.target;
                        matched.window = window->Handle();
                        rsf_copy_action_to_event(matched, spec.action);
                        hasMatch = true;
                        break;
                    }
                }
            }
        }
        // 3. Menu / toolbar / tray accelerators.
        if (!hasMatch) {
            auto accels = g_chrome_accels.find(window->Handle());
            if (accels != g_chrome_accels.end()) {
                for (const RsfChromeAccel& accel : accels->second) {
                    if (rsf_chrome_matches(accel, key, codepoint, ctrl, shift,
                            alt, meta)) {
                        matched.kind = RSF_EV_MENU_ACTION;
                        matched.node = accel.target;
                        matched.window = window->Handle();
                        rsf_copy_action_to_event(matched, accel.action);
                        hasMatch = true;
                        break;
                    }
                }
            }
        }
    }
    if (hasMatch) {
        enqueue_event(matched);
        return true;
    }

    // 4. Modal dialogs: Escape cancels, plain Enter activates a default
    // button (when one was declared).
    if (!window->fMain) {
        bool plain = !ctrl && !shift && !alt && !meta;
        if (plain && key == RSF_KEY_ESCAPE) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_KEY_DOWN;
            event.node = window->fNode;
            event.window = window->Handle();
            event.key = RSF_KEY_ESCAPE;
            enqueue_event(event);
            return true;
        }
        if (plain && key == RSF_KEY_ENTER
            && window->fDefaultButton != nullptr) {
            RsfHaikuEvent event{};
            event.kind = RSF_EV_KEY_DOWN;
            event.node = window->fNode;
            event.window = window->Handle();
            event.key = RSF_KEY_ENTER;
            enqueue_event(event);
            return true;
        }
    }
    return false;
}

// ---------------------------------------------------------------------------
// Standard native dialogs / services
// ---------------------------------------------------------------------------

static uint64_t rsf_next_token()
{
    static uint64_t next = 1;
    uint64_t token = next++;
    if (next == 0)
        next = 1;
    if (token == 0)
        token = rsf_next_token();
    return token;
}

static void enqueue_dialog_done(uint64_t token, bool accepted)
{
    RsfHaikuEvent event{};
    event.kind = RSF_EV_DIALOG_DONE;
    event.node = token;
    event.flags = accepted ? 1 : 0;
    enqueue_event(event);
}

class RsfAlert : public BAlert {
public:
    RsfAlert(uint64_t token, int32_t cancelWhich, const char* title,
        const char* text, const char* button1, const char* button2,
        const char* button3, button_width width, alert_type type)
        : BAlert(title, text, button1, button2, button3, width, type),
          fToken(token),
          fCancelWhich(cancelWhich)
    {
    }

    uint64_t fToken;
    int32_t fCancelWhich;
    RsfWindow* fParent = nullptr;
    std::atomic<bool> fNotified{false};

    void Show() override
    {
        // BAlert::_Prepare() resizes to the final preferred size right before
        // Go() calls Show(), so center/clamp here once the size is known.
        rsf_center_modal_window(this, fParent, true);
        BAlert::Show();
    }

    void NotifyCompletion(int32_t which)
    {
        // Both a button press (via the invoker) and a window-manager close
        // (via QuitRequested) run on this window's thread. Only the first one
        // may send the completion message.
        if (fNotified.exchange(true, std::memory_order_acq_rel))
            return;
        BMessage notification('rsal');
        notification.AddInt64("token", (int64)fToken);
        notification.AddInt32("which", which);
        if (be_app_messenger.IsValid())
            be_app_messenger.SendMessage(&notification);
    }

    // Keep the window alive but hidden after the user picks a button or the
    // window manager closes it. Completion is handled on the application/main
    // thread, which joins the window thread before destroying invoker/entry.
    bool QuitRequested() override
    {
        NotifyCompletion(fCancelWhich);
        Hide();
        return false;
    }
};

class RsfAlertInvoker : public BInvoker {
public:
    RsfAlertInvoker(RsfAlert* alert, uint64_t token)
        : BInvoker(new BMessage('rsal'), (const BHandler*)nullptr),
          fAlert(alert), fToken(token)
    {
    }

    ~RsfAlertInvoker() override {}

    RsfAlert* fAlert;
    uint64_t fToken;

    status_t Invoke(BMessage* message = nullptr) override
    {
        BMessage* msg = message != nullptr ? message : Message();
        int32 which = 0;
        if (msg != nullptr)
            msg->FindInt32("which", &which);
        if (fAlert != nullptr)
            fAlert->NotifyCompletion(which);
        return B_OK;
    }
};

struct RsfAlertEntry {
    uint64_t token = 0;
    RsfAlert* alert = nullptr;
    RsfAlertInvoker* invoker = nullptr;
    thread_id thread = -1;
};

static std::unordered_map<uint64_t, RsfAlertEntry> g_alerts;

// Close/join an alert window on the main thread and release its invoker.
// Returns false without touching the invoker if the window lock timed out.
static bool rsf_destroy_alert_entry(RsfAlertEntry& entry)
{
    bool destroyed = true;
    if (entry.alert != nullptr) {
        if (entry.alert->LockWithTimeout(3000000) != B_OK) {
            destroyed = false;
        } else {
            // BLooper::Quit from a non-window thread waits for the window
            // thread to exit and deletes the BWindow object.
            entry.alert->Quit();
            entry.alert = nullptr;
            entry.thread = -1;
        }
    }
    if (destroyed) {
        delete entry.invoker;
        entry.invoker = nullptr;
    }
    return destroyed;
}

static bool rsf_complete_alert(uint64_t token, int32 which)
{
    auto it = g_alerts.find(token);
    if (it == g_alerts.end())
        return false;
    RsfAlertEntry entry = it->second;
    g_alerts.erase(it);
    bool destroyed = rsf_destroy_alert_entry(entry);
    if (!destroyed)
        g_alerts[token] = entry; // keep for shutdown retry; invoker stays alive
    enqueue_dialog_done(token, which == 0);
    return true;
}

static bool rsf_glob_match(const char* pattern, const char* text)
{
    std::string p = rsf_lower(pattern != nullptr ? pattern : "");
    std::string s = rsf_lower(text != nullptr ? text : "");
    size_t pi = 0, si = 0;
    size_t star = std::string::npos;
    size_t mark = 0;
    while (si < s.size()) {
        if (pi < p.size() && (p[pi] == '?' || p[pi] == s[si])) {
            ++pi;
            ++si;
        } else if (pi < p.size() && p[pi] == '*') {
            star = pi++;
            mark = si;
        } else if (star != std::string::npos) {
            pi = star + 1;
            si = ++mark;
        } else {
            return false;
        }
    }
    while (pi < p.size() && p[pi] == '*')
        ++pi;
    return pi == p.size();
}

static void rsf_parse_file_filter(const char* filter,
    std::vector<std::string>& patterns, bool& allFiles)
{
    patterns.clear();
    allFiles = false;
    if (filter == nullptr || grid_trim(filter).empty()) {
        allFiles = true;
        return;
    }
    std::string text = filter;
    size_t pos = 0;
    while (pos <= text.size()) {
        size_t sep = text.find(";;", pos);
        std::string group = sep == std::string::npos
            ? text.substr(pos) : text.substr(pos, sep - pos);
        group = grid_trim(group);
        if (!group.empty()) {
            std::string name;
            std::string spec = group;
            size_t open = group.find('(');
            size_t close = group.rfind(')');
            if (open != std::string::npos && close != std::string::npos
                && close > open) {
                name = grid_trim(group.substr(0, open));
                spec = group.substr(open + 1, close - open - 1);
            }
            if (rsf_lower(name).find("all files") != std::string::npos
                || rsf_lower(group) == "all files") {
                allFiles = true;
            }
            size_t p = 0;
            while (p < spec.size()) {
                while (p < spec.size()
                    && (std::isspace((unsigned char)spec[p]) || spec[p] == ','
                        || spec[p] == ';'))
                    ++p;
                size_t start = p;
                while (p < spec.size()
                    && !std::isspace((unsigned char)spec[p]) && spec[p] != ','
                    && spec[p] != ';')
                    ++p;
                if (p <= start)
                    continue;
                std::string token = spec.substr(start, p - start);
                while (!token.empty()
                    && (token.front() == '"' || token.front() == '\''
                        || token.front() == '('))
                    token.erase(token.begin());
                while (!token.empty()
                    && (token.back() == '"' || token.back() == '\''
                        || token.back() == ')'))
                    token.pop_back();
                if (token.empty())
                    continue;
                if (token == "*") {
                    allFiles = true;
                    continue;
                }
                std::string lower = rsf_lower(token);
                if (lower == "all" || lower == "files")
                    continue;
                if (token.find('*') == std::string::npos
                    && token.find('?') == std::string::npos) {
                    if (token[0] == '.')
                        token = "*" + token;
                    else
                        token = "*." + token;
                }
                patterns.push_back(token);
            }
        }
        if (sep == std::string::npos)
            break;
        pos = sep + 2;
    }
    // Haiku's BFilePanel has no filter dropdown, so when concrete glob
    // patterns are present use them even if the Qt-style filter also lists an
    // "All files (*)" fallback group.
    allFiles = patterns.empty();
}

class RsfGlobRefFilter : public BRefFilter {
public:
    RsfGlobRefFilter(const std::vector<std::string>& patterns, bool allFiles)
        : fPatterns(patterns), fAllFiles(allFiles)
    {
    }

    bool Filter(const entry_ref* ref, BNode* node, struct stat_beos* stat,
        const char* mimeType) override
    {
        (void)node;
        (void)stat;
        (void)mimeType;
        if (ref == nullptr || ref->name == nullptr)
            return false;
        BEntry entry(ref);
        if (entry.InitCheck() == B_OK && entry.IsDirectory())
            return true;
        if (fAllFiles)
            return true;
        for (const std::string& pattern : fPatterns) {
            if (rsf_glob_match(pattern.c_str(), ref->name))
                return true;
        }
        return false;
    }

    std::vector<std::string> fPatterns;
    bool fAllFiles;
};

struct RsfFilePanelState {
    uint64_t token = 0;
    BFilePanel* panel = nullptr;
    RsfGlobRefFilter* filter = nullptr;
    std::string result;
    bool accepted = false;
    bool done = false;
};

static std::unordered_map<uint64_t, RsfFilePanelState*> g_file_tokens;
static std::unordered_map<BFilePanel*, uint64_t> g_file_panels;

static void rsf_place_view(BView* view, float x, float y, float width,
    float height)
{
    if (view == nullptr)
        return;
    view->MoveTo(x, y);
    view->ResizeTo(std::max(1.0f, width), std::max(1.0f, height));
}

static BStringView* rsf_add_label(BWindow* window, const char* text, float x,
    float y, float width, float height)
{
    BStringView* label = new BStringView(BRect(0, 0, 0, 0), "rsfusion-label",
        text != nullptr ? text : "");
    window->AddChild(label);
    rsf_place_view(label, x, y, width, height);
    return label;
}

static BButton* rsf_add_button(BWindow* window, const char* label,
    uint32_t message, float x, float y, float width, float height)
{
    BButton* button = new BButton(BRect(0, 0, 0, 0), "rsfusion-button",
        label != nullptr ? label : "", new BMessage(message));
    window->AddChild(button);
    button->SetTarget(window);
    rsf_place_view(button, x, y, width, height);
    return button;
}

static BButton* rsf_add_ok_cancel(BWindow* window, float width, float height)
{
    float bw = 82.0f;
    float bh = 26.0f;
    float cancelX = width - 12.0f - bw;
    float okX = cancelX - 8.0f - bw;
    float y = height - 12.0f - bh;
    rsf_add_button(window, "Cancel", 'rscn', cancelX, y, bw, bh);
    BButton* ok = rsf_add_button(window, "OK", 'rsok', okX, y, bw, bh);
    window->SetDefaultButton(ok);
    return ok;
}

class RsfCallbackMenuItem : public BMenuItem {
public:
    RsfCallbackMenuItem(const char* label, std::function<void()> action)
        : BMenuItem(label, new BMessage('rscb')),
          fAction(std::move(action))
    {
    }

    std::function<void()> fAction;

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (fAction)
            fAction();
        return B_OK;
    }
};

class RsfNativeDialog : public BWindow {
public:
    RsfNativeDialog(uint64_t token, RsfWindow* parent, const char* title,
        float width, float height)
        : BWindow(BRect(0, 0, width, height), title != nullptr ? title : "",
              B_TITLED_WINDOW_LOOK, B_MODAL_APP_WINDOW_FEEL,
              B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_NOT_MINIMIZABLE),
          fToken(token), fParent(parent), fAccepted(false), fDone(false),
          fInt(0), fDouble(0.0), fIndex(0), fSize(12), fBold(false),
          fItalic(false), fUnderline(false), fStrikeout(false)
    {
        fColor.red = 0;
        fColor.green = 0;
        fColor.blue = 0;
        fColor.alpha = 255;
        rsf_bind_modal_window(this, fParent);
    }

    uint64_t fToken;
    RsfWindow* fParent;
    bool fAccepted;
    bool fDone;
    std::string fText;
    std::string fFamily;
    int64_t fInt;
    double fDouble;
    int32_t fIndex;
    rgb_color fColor;
    int32_t fSize;
    bool fBold;
    bool fItalic;
    bool fUnderline;
    bool fStrikeout;

    virtual void OnAccept() {}
    virtual void OnStep(int32_t direction) { (void)direction; }
    virtual BView* InitialFocus() { return nullptr; }

    void Complete(bool accepted)
    {
        if (fDone)
            return;
        if (accepted)
            OnAccept();
        fDone = true;
        fAccepted = accepted;
        Hide();
        enqueue_dialog_done(fToken, accepted);
    }

    void ShowCenteredAndFocus()
    {
        rsf_center_modal_window(this, fParent, true);
        Show();
        if (LockWithTimeout(1000000) == B_OK) {
            if (BView* focus = InitialFocus())
                focus->MakeFocus(true);
            Unlock();
        }
    }

    bool QuitRequested() override
    {
        Complete(false);
        return false;
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr) {
            if (message->what == 'rsok') {
                Complete(true);
                return;
            }
            if (message->what == 'rscn') {
                Complete(false);
                return;
            }
            if (message->what == 'rsup') {
                OnStep(1);
                return;
            }
            if (message->what == 'rsdn') {
                OnStep(-1);
                return;
            }
        }
        BWindow::MessageReceived(message);
    }

    void DispatchMessage(BMessage* message, BHandler* handler) override
    {
        if (message != nullptr && message->what == B_KEY_DOWN) {
            const char* bytes = nullptr;
            if (message->FindString("bytes", &bytes) == B_OK
                && bytes != nullptr && bytes[0] != '\0') {
                int32 mods = 0;
                message->FindInt32("modifiers", &mods);
                bool plain = (mods & (B_SHIFT_KEY | B_CONTROL_KEY
                    | B_OPTION_KEY | B_COMMAND_KEY | B_MENU_KEY)) == 0;
                if (plain && (unsigned char)bytes[0] == B_ESCAPE) {
                    Complete(false);
                    return;
                }
                if (plain && ((unsigned char)bytes[0] == B_RETURN
                        || (unsigned char)bytes[0] == '\r')) {
                    Complete(true);
                    return;
                }
            }
        }
        BWindow::DispatchMessage(message, handler);
    }
};

static std::unordered_map<uint64_t, RsfNativeDialog*> g_native_dialogs;

class RsfTextInputDialog : public RsfNativeDialog {
public:
    RsfTextInputDialog(uint64_t token, RsfWindow* parent, const char* title,
        const char* label, const char* initial, bool password)
        : RsfNativeDialog(token, parent, title, 380.0f, 110.0f)
    {
        bool hasLabel = label != nullptr && label[0] != '\0';
        float fieldY = 16.0f;
        if (hasLabel) {
            rsf_add_label(this, label, 12.0f, 12.0f, 356.0f, 18.0f);
            fieldY = 38.0f;
        }
        fField = new BTextControl(BRect(0, 0, 0, 0), "rsfusion-input", "",
            initial != nullptr ? initial : "", new BMessage('rsit'));
        AddChild(fField);
        fField->SetTarget(this);
        fField->SetDivider(0.0f);
        rsf_place_view(fField, 12.0f, fieldY, 356.0f, 26.0f);
        if (password && fField->TextView() != nullptr)
            fField->TextView()->HideTyping(true);
        float height = hasLabel ? 108.0f : 90.0f;
        ResizeTo(380.0f, height);
        rsf_add_ok_cancel(this, 380.0f, height);
    }

    BTextControl* fField = nullptr;

    void OnAccept() override
    {
        if (fField != nullptr)
            fText = fField->Text() != nullptr ? fField->Text() : "";
    }

    BView* InitialFocus() override
    {
        if (fField == nullptr)
            return nullptr;
        return fField->TextView() != nullptr
            ? (BView*)fField->TextView() : (BView*)fField;
    }
};

class RsfIntInputDialog : public RsfNativeDialog {
public:
    RsfIntInputDialog(uint64_t token, RsfWindow* parent, const char* title,
        const char* label, int64_t initial, int64_t min, int64_t max,
        int64_t step)
        : RsfNativeDialog(token, parent, title, 380.0f, 140.0f),
          fMin(min), fMax(max), fStep(step > 0 ? step : 1)
    {
        bool hasLabel = label != nullptr && label[0] != '\0';
        float fieldY = 16.0f;
        if (hasLabel) {
            rsf_add_label(this, label, 12.0f, 12.0f, 356.0f, 18.0f);
            fieldY = 38.0f;
        }
        int64_t lo = min <= max ? min : min;
        int64_t hi = min <= max ? max : min;
        fValue = std::clamp(initial, lo, hi);
        std::string seed = std::to_string(fValue);
        fField = new BTextControl(BRect(0, 0, 0, 0), "rsfusion-int", "",
            seed.c_str(), new BMessage('rsit'));
        AddChild(fField);
        fField->SetTarget(this);
        fField->SetDivider(0.0f);
        rsf_place_view(fField, 12.0f, fieldY, 274.0f, 26.0f);
        rsf_add_button(this, "-", 'rsdn', 292.0f, fieldY, 30.0f, 26.0f);
        rsf_add_button(this, "+", 'rsup', 326.0f, fieldY, 30.0f, 26.0f);
        float height = hasLabel ? 122.0f : 104.0f;
        ResizeTo(380.0f, height);
        rsf_add_ok_cancel(this, 380.0f, height);
    }

    BTextControl* fField = nullptr;
    int64_t fMin;
    int64_t fMax;
    int64_t fStep;
    int64_t fValue;

    int64_t ClampValue(int64_t value) const
    {
        if (fMin <= fMax)
            return std::clamp(value, fMin, fMax);
        return fMin;
    }

    void OnStep(int32_t direction) override
    {
        if (fField == nullptr)
            return;
        std::string text = fField->Text() != nullptr ? fField->Text() : "";
        char* endp = nullptr;
        long long parsed = std::strtoll(grid_trim(text).c_str(), &endp, 10);
        int64_t base = (endp != nullptr && *endp == '\0')
            ? (int64_t)parsed : fValue;
        fValue = ClampValue(base + (int64_t)direction * fStep);
        fField->SetText(std::to_string(fValue).c_str());
    }

    void OnAccept() override
    {
        if (fField != nullptr) {
            std::string text = fField->Text() != nullptr ? fField->Text() : "";
            char* endp = nullptr;
            long long parsed = std::strtoll(grid_trim(text).c_str(), &endp, 10);
            if (endp != nullptr && *endp == '\0')
                fValue = (int64_t)parsed;
            fValue = ClampValue(fValue);
        }
        fInt = fValue;
    }

    BView* InitialFocus() override
    {
        if (fField == nullptr)
            return nullptr;
        return fField->TextView() != nullptr
            ? (BView*)fField->TextView() : (BView*)fField;
    }
};

class RsfDoubleInputDialog : public RsfNativeDialog {
public:
    RsfDoubleInputDialog(uint64_t token, RsfWindow* parent, const char* title,
        const char* label, double initial, double min, double max,
        int32_t decimals)
        : RsfNativeDialog(token, parent, title, 380.0f, 140.0f),
          fMin(min), fMax(max), fDecimals(std::clamp(decimals, 0, 10))
    {
        bool hasLabel = label != nullptr && label[0] != '\0';
        float fieldY = 16.0f;
        if (hasLabel) {
            rsf_add_label(this, label, 12.0f, 12.0f, 356.0f, 18.0f);
            fieldY = 38.0f;
        }
        double lo = min;
        double hi = max;
        if (min > max) {
            hi = min;
            lo = min;
        }
        double seed = std::isfinite(initial) ? initial : lo;
        fValue = std::clamp(seed, lo, hi);
        std::string text = format_float(fValue, fDecimals);
        fField = new BTextControl(BRect(0, 0, 0, 0), "rsfusion-double", "",
            text.c_str(), new BMessage('rsit'));
        AddChild(fField);
        fField->SetTarget(this);
        fField->SetDivider(0.0f);
        rsf_place_view(fField, 12.0f, fieldY, 274.0f, 26.0f);
        rsf_add_button(this, "-", 'rsdn', 292.0f, fieldY, 30.0f, 26.0f);
        rsf_add_button(this, "+", 'rsup', 326.0f, fieldY, 30.0f, 26.0f);
        float height = hasLabel ? 122.0f : 104.0f;
        ResizeTo(380.0f, height);
        rsf_add_ok_cancel(this, 380.0f, height);
    }

    BTextControl* fField = nullptr;
    double fMin;
    double fMax;
    int32_t fDecimals;
    double fValue;

    double ClampValue(double value) const
    {
        if (std::isfinite(fMin) && std::isfinite(fMax) && fMin <= fMax)
            return std::clamp(value, fMin, fMax);
        if (std::isfinite(fMin) && value < fMin)
            return fMin;
        if (std::isfinite(fMax) && fMin <= fMax && value > fMax)
            return fMax;
        return value;
    }

    void OnStep(int32_t direction) override
    {
        if (fField == nullptr)
            return;
        std::string text = fField->Text() != nullptr ? fField->Text() : "";
        char* endp = nullptr;
        double parsed = std::strtod(grid_trim(text).c_str(), &endp);
        double base = (endp != nullptr && *endp == '\0' && std::isfinite(parsed))
            ? parsed : fValue;
        fValue = ClampValue(base + (double)direction);
        fField->SetText(format_float(fValue, fDecimals).c_str());
    }

    void OnAccept() override
    {
        if (fField != nullptr) {
            std::string text = fField->Text() != nullptr ? fField->Text() : "";
            char* endp = nullptr;
            double parsed = std::strtod(grid_trim(text).c_str(), &endp);
            if (endp != nullptr && *endp == '\0' && std::isfinite(parsed))
                fValue = parsed;
            fValue = ClampValue(fValue);
        }
        fDouble = fValue;
    }

    BView* InitialFocus() override
    {
        if (fField == nullptr)
            return nullptr;
        return fField->TextView() != nullptr
            ? (BView*)fField->TextView() : (BView*)fField;
    }
};

class RsfItemInputDialog : public RsfNativeDialog {
public:
    RsfItemInputDialog(uint64_t token, RsfWindow* parent, const char* title,
        const char* label, const std::vector<std::string>& items,
        int32_t current, bool editable)
        : RsfNativeDialog(token, parent, title, 380.0f, 150.0f),
          fItems(items), fCurrent(current), fSelected(-1),
          fOriginalCurrent(current), fEditable(editable)
    {
        bool hasLabel = label != nullptr && label[0] != '\0';
        float fieldY = 16.0f;
        if (hasLabel) {
            rsf_add_label(this, label, 12.0f, 12.0f, 356.0f, 18.0f);
            fieldY = 38.0f;
        }
        fMenu = new BPopUpMenu("rsfusion-items", true, true);
        for (size_t i = 0; i < fItems.size(); ++i) {
            int32_t index = (int32_t)i;
            std::string itemText = fItems[i];
            RsfCallbackMenuItem* item = new RsfCallbackMenuItem(
                itemText.c_str(), [this, index, itemText]() {
                    fSelected = index;
                    if (fEdit != nullptr)
                        fEdit->SetText(itemText.c_str());
                });
            fMenu->AddItem(item);
        }
        if (!fItems.empty()) {
            int32_t selected = current >= 0 && current < (int32_t)fItems.size()
                ? current : 0;
            if (BMenuItem* item = fMenu->ItemAt(selected))
                item->SetMarked(true);
            fSelected = selected;
        }
        fMenu->SetLabelFromMarked(true);
        fField = new BMenuField(BRect(0, 0, 0, 0), "rsfusion-item-field", "",
            fMenu, B_FOLLOW_NONE, B_WILL_DRAW | B_NAVIGABLE);
        AddChild(fField);
        fField->SetDivider(0.0f);
        float height = hasLabel ? 152.0f : 134.0f;
        if (fEditable) {
            rsf_place_view(fField, 12.0f, fieldY, 356.0f, 28.0f);
            fEdit = new BTextControl(BRect(0, 0, 0, 0), "rsfusion-item-edit",
                "", "", new BMessage('rsit'));
            AddChild(fEdit);
            fEdit->SetTarget(this);
            fEdit->SetDivider(0.0f);
            if (!fItems.empty()) {
                int32_t selected = current >= 0
                    && current < (int32_t)fItems.size() ? current : 0;
                fEdit->SetText(fItems[selected].c_str());
            }
            rsf_place_view(fEdit, 12.0f, fieldY + 34.0f, 356.0f, 26.0f);
            height = hasLabel ? 184.0f : 166.0f;
        } else {
            rsf_place_view(fField, 12.0f, fieldY, 356.0f, 28.0f);
        }
        ResizeTo(380.0f, height);
        rsf_add_ok_cancel(this, 380.0f, height);
    }

    std::vector<std::string> fItems;
    int32_t fCurrent;
    int32_t fSelected;
    int32_t fOriginalCurrent;
    bool fEditable;
    BPopUpMenu* fMenu = nullptr;
    BMenuField* fField = nullptr;
    BTextControl* fEdit = nullptr;

    void OnAccept() override
    {
        if (fItems.empty()) {
            fIndex = -1;
            return;
        }
        if (fEditable && fEdit != nullptr) {
            std::string text = fEdit->Text() != nullptr ? fEdit->Text() : "";
            for (size_t i = 0; i < fItems.size(); ++i) {
                if (fItems[i] == text) {
                    fIndex = (int32_t)i;
                    return;
                }
            }
            fIndex = fOriginalCurrent >= 0
                && fOriginalCurrent < (int32_t)fItems.size()
                ? fOriginalCurrent : 0;
            return;
        }
        fIndex = fSelected >= 0 && fSelected < (int32_t)fItems.size()
            ? fSelected : 0;
    }

    BView* InitialFocus() override
    {
        if (fEditable && fEdit != nullptr) {
            if (fEdit->TextView() != nullptr)
                return fEdit->TextView();
            return fEdit;
        }
        return fField;
    }
};

class RsfColorDialog : public RsfNativeDialog {
public:
    RsfColorDialog(uint64_t token, RsfWindow* parent, rgb_color initial)
        : RsfNativeDialog(token, parent, "Select Color", 360.0f, 250.0f)
    {
        fColor = initial;
        fControl = new BColorControl(BPoint(12.0f, 12.0f), B_CELLS_16x16,
            10.0f, "rsfusion-color");
        AddChild(fControl);
        fControl->SetValue(initial);
        float cw = 0.0f, ch = 0.0f;
        fControl->GetPreferredSize(&cw, &ch);
        if (cw < 100.0f)
            cw = 320.0f;
        if (ch < 80.0f)
            ch = 180.0f;
        cw = std::max(120.0f, std::min(cw, 520.0f));
        ch = std::max(80.0f, std::min(ch, 300.0f));
        float width = cw + 24.0f;
        float height = ch + 24.0f + 44.0f;
        ResizeTo(width, height);
        rsf_place_view(fControl, 12.0f, 12.0f, cw, ch);
        rsf_add_ok_cancel(this, width, height);
    }

    BColorControl* fControl = nullptr;

    void OnAccept() override
    {
        if (fControl != nullptr)
            fColor = fControl->ValueAsColor();
    }

    BView* InitialFocus() override { return fControl; }
};

class RsfFontDialog : public RsfNativeDialog {
public:
    struct StyleInfo {
        std::string name;
        uint16_t face = 0;
    };

    RsfFontDialog(uint64_t token, RsfWindow* parent, const char* family,
        int32_t size, bool bold, bool italic, bool underline, bool strikeout)
        : RsfNativeDialog(token, parent, "Select Font", 460.0f, 290.0f),
          fSize(size > 0 ? size : 12), fBold(bold), fItalic(italic),
          fUnderline(underline), fStrikeout(strikeout)
    {
        LoadFamilies();
        std::string wanted = family != nullptr ? family : "";
        std::string lower = rsf_lower(wanted);
        if (lower.empty() || lower == "sans-serif" || lower == "sans"
            || lower == "sans serif" || lower == "system-ui"
            || lower == "system ui" || lower == "default" || lower == "ui"
            || lower == "monospace") {
            BFont fallback(lower == "monospace" ? *be_fixed_font
                : *be_plain_font);
            font_family fam;
            font_style sty;
            fallback.GetFamilyAndStyle(&fam, &sty);
            wanted = fam;
        }
        fFamily = ResolveFamily(wanted);
        if (fFamily.empty() && !fFamilies.empty())
            fFamily = fFamilies[0];

        float labelX = 12.0f;
        float fieldX = 86.0f;
        float fieldW = 356.0f;
        rsf_add_label(this, "Family:", labelX, 18.0f, 70.0f, 18.0f);
        fFamilyMenu = new BPopUpMenu("rsfusion-font-family", true, true);
        for (size_t i = 0; i < fFamilies.size(); ++i) {
            std::string name = fFamilies[i];
            RsfCallbackMenuItem* item = new RsfCallbackMenuItem(
                name.c_str(), [this, name]() { SelectFamily(name); });
            fFamilyMenu->AddItem(item);
            if (name == fFamily)
                item->SetMarked(true);
            fFamilyItems.push_back(item);
        }
        fFamilyMenu->SetLabelFromMarked(true);
        fFamilyField = new BMenuField(BRect(0, 0, 0, 0),
            "rsfusion-font-family-field", "", fFamilyMenu, B_FOLLOW_NONE,
            B_WILL_DRAW | B_NAVIGABLE);
        AddChild(fFamilyField);
        fFamilyField->SetDivider(0.0f);
        rsf_place_view(fFamilyField, fieldX, 12.0f, fieldW, 28.0f);

        rsf_add_label(this, "Style:", labelX, 52.0f, 70.0f, 18.0f);
        fStyleMenu = new BPopUpMenu("rsfusion-font-style", true, true);
        fStyleMenu->SetLabelFromMarked(true);
        fStyleField = new BMenuField(BRect(0, 0, 0, 0),
            "rsfusion-font-style-field", "", fStyleMenu, B_FOLLOW_NONE,
            B_WILL_DRAW | B_NAVIGABLE);
        AddChild(fStyleField);
        fStyleField->SetDivider(0.0f);
        rsf_place_view(fStyleField, fieldX, 46.0f, fieldW, 28.0f);
        PopulateStyles(fBold, fItalic);

        rsf_add_label(this, "Size:", labelX, 86.0f, 70.0f, 18.0f);
        std::string sizeText = std::to_string(fSize);
        fSizeField = new BTextControl(BRect(0, 0, 0, 0),
            "rsfusion-font-size", "", sizeText.c_str(),
            new BMessage('rsit'));
        AddChild(fSizeField);
        fSizeField->SetTarget(this);
        fSizeField->SetDivider(0.0f);
        rsf_place_view(fSizeField, fieldX, 80.0f, 80.0f, 26.0f);

        fBoldCheck = new BCheckBox(BRect(0, 0, 0, 0), "bold", "Bold",
            new BMessage('rsfm'));
        AddChild(fBoldCheck);
        rsf_place_view(fBoldCheck, 12.0f, 120.0f, 100.0f, 24.0f);
        fBoldCheck->SetValue(fBold ? B_CONTROL_ON : B_CONTROL_OFF);
        fItalicCheck = new BCheckBox(BRect(0, 0, 0, 0), "italic", "Italic",
            new BMessage('rsfm'));
        AddChild(fItalicCheck);
        rsf_place_view(fItalicCheck, 120.0f, 120.0f, 100.0f, 24.0f);
        fItalicCheck->SetValue(fItalic ? B_CONTROL_ON : B_CONTROL_OFF);
        fUnderlineCheck = new BCheckBox(BRect(0, 0, 0, 0), "underline",
            "Underline", new BMessage('rsfm'));
        AddChild(fUnderlineCheck);
        rsf_place_view(fUnderlineCheck, 228.0f, 120.0f, 110.0f, 24.0f);
        fUnderlineCheck->SetValue(fUnderline ? B_CONTROL_ON : B_CONTROL_OFF);
        fStrikeCheck = new BCheckBox(BRect(0, 0, 0, 0), "strikeout",
            "Strikeout", new BMessage('rsfm'));
        AddChild(fStrikeCheck);
        rsf_place_view(fStrikeCheck, 340.0f, 120.0f, 108.0f, 24.0f);
        fStrikeCheck->SetValue(fStrikeout ? B_CONTROL_ON : B_CONTROL_OFF);
        rsf_add_ok_cancel(this, 460.0f, 290.0f);
    }

    std::vector<std::string> fFamilies;
    std::vector<StyleInfo> fStyles;
    std::vector<BMenuItem*> fFamilyItems;
    std::string fFamily;
    int32_t fSize;
    bool fBold;
    bool fItalic;
    bool fUnderline;
    bool fStrikeout;
    BPopUpMenu* fFamilyMenu = nullptr;
    BMenuField* fFamilyField = nullptr;
    BPopUpMenu* fStyleMenu = nullptr;
    BMenuField* fStyleField = nullptr;
    BTextControl* fSizeField = nullptr;
    BCheckBox* fBoldCheck = nullptr;
    BCheckBox* fItalicCheck = nullptr;
    BCheckBox* fUnderlineCheck = nullptr;
    BCheckBox* fStrikeCheck = nullptr;

    void LoadFamilies()
    {
        int32_t count = count_font_families();
        for (int32_t i = 0; i < count; ++i) {
            font_family name;
            if (get_font_family(i, &name) == B_OK)
                fFamilies.emplace_back(name);
        }
    }

    std::string ResolveFamily(const std::string& wanted) const
    {
        std::string lower = rsf_lower(wanted);
        for (const std::string& family : fFamilies) {
            if (rsf_lower(family) == lower)
                return family;
        }
        return wanted;
    }

    void PopulateStyles(bool preferBold, bool preferItalic)
    {
        fStyles.clear();
        if (fStyleMenu != nullptr)
            fStyleMenu->RemoveItems(0, fStyleMenu->CountItems(), true);
        if (fFamily.empty())
            return;
        font_family familyName;
        std::strncpy(familyName, fFamily.c_str(), sizeof(familyName) - 1);
        familyName[sizeof(familyName) - 1] = '\0';
        int32_t count = count_font_styles(familyName);
        bool havePreferred = false;
        for (int32_t i = 0; i < count; ++i) {
            font_style style;
            uint16_t face = 0;
            if (get_font_style(familyName, i, &style, &face) != B_OK)
                continue;
            StyleInfo info;
            info.name = style;
            info.face = face;
            fStyles.push_back(info);
        }
        if (fStyles.empty())
            return;
        int preferred = 0;
        for (size_t i = 0; i < fStyles.size(); ++i) {
            bool b = (fStyles[i].face & B_BOLD_FACE) != 0;
            bool it = (fStyles[i].face & B_ITALIC_FACE) != 0;
            if (b == preferBold && it == preferItalic) {
                preferred = (int)i;
                havePreferred = true;
                break;
            }
        }
        if (!havePreferred) {
            for (size_t i = 0; i < fStyles.size(); ++i) {
                if (rsf_lower(fStyles[i].name).find("regular")
                    != std::string::npos) {
                    preferred = (int)i;
                    break;
                }
            }
        }
        for (size_t i = 0; i < fStyles.size(); ++i) {
            StyleInfo info = fStyles[i];
            RsfCallbackMenuItem* item = new RsfCallbackMenuItem(
                info.name.c_str(), [this, info]() {
                    if (fBoldCheck != nullptr)
                        fBoldCheck->SetValue(
                            (info.face & B_BOLD_FACE) ? B_CONTROL_ON
                                : B_CONTROL_OFF);
                    if (fItalicCheck != nullptr)
                        fItalicCheck->SetValue(
                            (info.face & B_ITALIC_FACE) ? B_CONTROL_ON
                                : B_CONTROL_OFF);
                });
            if ((int)i == preferred)
                item->SetMarked(true);
            fStyleMenu->AddItem(item);
        }
        fStyleMenu->SetLabelFromMarked(true);
        if (fStyleField != nullptr)
            fStyleField->Invalidate();
    }

    void SelectFamily(const std::string& family)
    {
        fFamily = family;
        bool preferBold = fBoldCheck != nullptr
            && fBoldCheck->Value() == B_CONTROL_ON;
        bool preferItalic = fItalicCheck != nullptr
            && fItalicCheck->Value() == B_CONTROL_ON;
        PopulateStyles(preferBold, preferItalic);
        if (fFamilyField != nullptr)
            fFamilyField->Invalidate();
    }

    void OnAccept() override
    {
        fFamily = fFamily.empty() ? std::string("") : fFamily;
        if (fSizeField != nullptr) {
            std::string text = fSizeField->Text() != nullptr
                ? fSizeField->Text() : "";
            char* endp = nullptr;
            long parsed = std::strtol(grid_trim(text).c_str(), &endp, 10);
            if (endp != nullptr && *endp == '\0' && parsed > 0)
                fSize = (int32_t)std::min<long>(parsed, 1000);
        }
        if (fBoldCheck != nullptr)
            fBold = fBoldCheck->Value() == B_CONTROL_ON;
        if (fItalicCheck != nullptr)
            fItalic = fItalicCheck->Value() == B_CONTROL_ON;
        if (fUnderlineCheck != nullptr)
            fUnderline = fUnderlineCheck->Value() == B_CONTROL_ON;
        if (fStrikeCheck != nullptr)
            fStrikeout = fStrikeCheck->Value() == B_CONTROL_ON;
        if (fFamily.empty() && !fFamilies.empty())
            fFamily = fFamilies[0];
    }

    BView* InitialFocus() override
    {
        if (fSizeField != nullptr && fSizeField->TextView() != nullptr)
            return fSizeField->TextView();
        return fFamilyField != nullptr ? (BView*)fFamilyField : nullptr;
    }
};

class RsfProgressWindow : public BWindow {
public:
    RsfProgressWindow(uint64_t token, RsfWindow* parent, const char* title,
        const char* label, int64_t minValue, int64_t maxValue,
        bool cancelable)
        : BWindow(BRect(0, 0, 360, 120), title != nullptr ? title : "",
              B_TITLED_WINDOW_LOOK, B_MODAL_APP_WINDOW_FEEL,
              B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_NOT_MINIMIZABLE),
          fToken(token), fMin(minValue), fMax(maxValue), fCancelled(false)
    {
        rsf_bind_modal_window(this, parent);
        rsf_center_modal_window(this, parent, true);
        fLabel = new BStringView(BRect(0, 0, 0, 0), "rsfusion-progress-label",
            label != nullptr ? label : "");
        AddChild(fLabel);
        rsf_place_view(fLabel, 12.0f, 12.0f, 336.0f, 18.0f);
        fBar = new BStatusBar(BRect(0, 0, 0, 0), "rsfusion-progress");
        AddChild(fBar);
        rsf_place_view(fBar, 12.0f, 38.0f, 336.0f, 22.0f);
        float range = (float)std::max<int64_t>(1, fMax - fMin);
        fBar->SetMaxValue(range);
        fBar->SetTo(0.0f);
        if (cancelable) {
            rsf_add_button(this, "Cancel", 'rscc', 266.0f, 78.0f, 82.0f,
                26.0f);
        }
    }

    uint64_t fToken;
    int64_t fMin;
    int64_t fMax;
    std::atomic<bool> fCancelled;
    BStringView* fLabel = nullptr;
    BStatusBar* fBar = nullptr;

    void MarkCancelled()
    {
        fCancelled.store(true);
        Hide();
    }

    bool QuitRequested() override
    {
        MarkCancelled();
        return false;
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == 'rscc') {
            MarkCancelled();
            return;
        }
        BWindow::MessageReceived(message);
    }

    void SetProgress(int64_t value, const char* label)
    {
        int64_t clamped = fMin <= fMax ? std::clamp(value, fMin, fMax)
            : value;
        float range = (float)std::max<int64_t>(1, fMax - fMin);
        float offset = (float)(clamped - fMin);
        if (fBar != nullptr) {
            fBar->SetMaxValue(range);
            fBar->SetTo(offset);
        }
        if (label != nullptr && label[0] != '\0' && fLabel != nullptr)
            fLabel->SetText(label);
    }
};

static std::unordered_map<uint64_t, RsfProgressWindow*> g_progress_windows;

static RsfWindow* rsf_parent_window(uint64_t parentHandle)
{
    auto it = g_windows.find(parentHandle);
    if (it != g_windows.end())
        return it->second;
    return nullptr;
}

static bool rsf_safe_destroy_window(BWindow* window, bool wasShown)
{
    if (window == nullptr)
        return true;
    if (!wasShown) {
        delete window;
        return true;
    }
    if (window->LockWithTimeout(3000000) != B_OK)
        return false; // never call unlocked Quit on timeout; leak safely
    window->Quit();
    return true;
}

static void rsf_destroy_bwindow(BWindow* window)
{
    rsf_safe_destroy_window(window, true);
}

struct WidgetRec {
    BView* view = nullptr;
    RsfWindow* window = nullptr;
    int32_t kind = 0;
    uint64_t cell_table = 0;
    int32_t cell_row = 0;
    int32_t cell_column = 0;
    bool cell_selected = false;
    bool cell_attach_pending = false;
    bool cell_table_colors_valid = false;
    bool cell_table_has_fg = false;
    bool cell_table_has_bg = false;
    rgb_color cell_sel_fg{};
    rgb_color cell_sel_bg{};
    rgb_color cell_table_fg{};
    rgb_color cell_table_bg{};
    std::string text;
    std::string placeholder;
    std::string href;
    std::vector<std::string> options;
    std::vector<std::string> tabs;
    std::vector<int32_t> selection;
    bool visible = true;
    bool enabled = true;
    bool has_fg = false;
    bool has_bg = false;
    rgb_color fg{};
    rgb_color bg{};
    bool horizontal = false;
    bool password = false;
    bool text_visible = true;
    bool default_button = false;
    int32_t align = 0;
    int32_t decimals = 2;
    int32_t min_i = 0;
    int32_t max_i = 99;
    int32_t value_i = 0;
    int32_t page_step = 10;
    int32_t selected_index = 0;
    double min_f = 0.0;
    double max_f = 99.99;
    double value_f = 0.0;
    BBitmap* icon = nullptr;
};

template <typename Fn>
bool with_window(RsfWindow* window, Fn&& fn)
{
    if (window == nullptr)
        return false;
    if (!window->fShown) {
        fn(window);
        return true;
    }
    if (window->LockWithTimeout(3000000) != B_OK)
        return false;
    fn(window);
    window->Unlock();
    return true;
}

// Look up a widget under the map mutex, then perform all mutation/read work
// while holding the owning window lock (and the recursive map mutex so the
// window-thread table helpers can never race an unordered_map access).
template <typename Fn>
bool with_widget(uint64_t node, Fn&& fn)
{
    RsfWindow* window = nullptr;
    {
        std::lock_guard<std::recursive_mutex> lock(g_widgets_mutex);
        auto it = g_widgets.find(node);
        if (it == g_widgets.end())
            return false;
        window = it->second.window;
    }
    if (window == nullptr)
        return false;
    return with_window(window, [&](RsfWindow* w) {
        std::lock_guard<std::recursive_mutex> lock(g_widgets_mutex);
        auto it = g_widgets.find(node);
        if (it == g_widgets.end() || it->second.window != w)
            return;
        fn(it->second, w);
    });
}

class RsfApplication : public BApplication {
public:
    RsfApplication()
        : BApplication("application/x-vnd.rsfusion")
    {
    }

    bool QuitRequested() override
    {
        RsfHaikuEvent event{};
        event.kind = RSF_EV_APP_QUIT;
        enqueue_event(event);
        return false;
    }

    void RefsReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == B_REFS_RECEIVED)
            MessageReceived(message);
        else
            BApplication::RefsReceived(message);
    }

    void MessageReceived(BMessage* message) override
    {
        if (message != nullptr && message->what == 'rsal') {
            int64 token = 0;
            int32 which = 0;
            message->FindInt64("token", &token);
            message->FindInt32("which", &which);
            rsf_complete_alert((uint64_t)token, which);
            return;
        }
        if (message != nullptr && (message->what == B_REFS_RECEIVED
                || message->what == B_SAVE_REQUESTED
                || message->what == B_CANCEL)) {
            RsfFilePanelState* state = nullptr;
            int64 token64 = 0;
            bool hasToken = message->FindInt64("rsf_token", &token64) == B_OK;
            if (hasToken) {
                auto stateIt = g_file_tokens.find((uint64_t)token64);
                if (stateIt != g_file_tokens.end())
                    state = stateIt->second;
            } else {
                // B_CANCEL without our token may carry the BFilePanel pointer
                // in "source"; only use this fallback when rsf_token is absent.
                void* source = nullptr;
                if (message->FindPointer("source", &source) == B_OK
                    && source != nullptr) {
                    BFilePanel* panel = static_cast<BFilePanel*>(source);
                    auto found = g_file_panels.find(panel);
                    if (found != g_file_panels.end()) {
                        auto stateIt = g_file_tokens.find(found->second);
                        if (stateIt != g_file_tokens.end())
                            state = stateIt->second;
                    }
                }
            }
            if (state != nullptr) {
                if (message->what == B_REFS_RECEIVED) {
                    if (!state->done) {
                        entry_ref ref;
                        if (message->FindRef("refs", &ref) == B_OK) {
                            BPath path(&ref);
                            if (path.Path() != nullptr)
                                state->result = path.Path();
                        }
                        state->accepted = true;
                        state->done = true;
                        enqueue_dialog_done(state->token, true);
                    }
                } else if (message->what == B_SAVE_REQUESTED) {
                    if (!state->done) {
                        entry_ref dir;
                        const char* name = nullptr;
                        if (message->FindRef("directory", &dir) == B_OK
                            && message->FindString("name", &name) == B_OK
                            && name != nullptr) {
                            BPath directory(&dir);
                            if (directory.Path() != nullptr) {
                                BPath full(directory.Path(), name);
                                if (full.Path() != nullptr)
                                    state->result = full.Path();
                            }
                        }
                        state->accepted = true;
                        state->done = true;
                        enqueue_dialog_done(state->token, true);
                    }
                } else if (!state->done) {
                    state->done = true;
                    state->accepted = false;
                    enqueue_dialog_done(state->token, false);
                }
            }
            return;
        }
        BApplication::MessageReceived(message);
    }

    void Pump()
    {
        for (int i = 0; i < 256; ++i) {
            BMessage* message = MessageFromPort(0);
            if (message == nullptr)
                break;
            DispatchMessage(message, this);
            delete message;
        }
    }
};

RsfApplication* g_app = nullptr;

static std::string widget_text_value(WidgetRec& rec)
{
    if (rec.view == nullptr)
        return rec.text;
    switch (rec.kind) {
        case RSF_WK_TEXTFIELD:
        case RSF_WK_DATEPICKER:
        case RSF_WK_TIMEPICKER:
            return static_cast<RsfTextFieldView*>(rec.view)->TextValue();
        case RSF_WK_TEXTAREA:
        case RSF_WK_RICHTEXTAREA:
        case RSF_WK_SPINBOX:
        case RSF_WK_DOUBLESPINBOX: {
            if (rec.kind == RSF_WK_SPINBOX
                || rec.kind == RSF_WK_DOUBLESPINBOX) {
                RsfSpinBoxView* spin = static_cast<RsfSpinBoxView*>(rec.view);
                return spin->fText != nullptr ? std::string(spin->fText->Text())
                    : std::string();
            }
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                BView* target = box->fScroll->Target();
                if (target != nullptr) {
                    BTextView* tv = static_cast<BTextView*>(target);
                    return tv->Text() != nullptr ? std::string(tv->Text())
                        : std::string();
                }
            }
            return rec.text;
        }
        default:
            return rec.text;
    }
}

static void apply_text_to_widget(WidgetRec& rec, const std::string& text)
{
    rec.text = text;
    if (rec.view == nullptr)
        return;
    switch (rec.kind) {
        case RSF_WK_BUTTON:
            static_cast<BButton*>(rec.view)->SetLabel(text.c_str());
            break;
        case RSF_WK_CHECKBOX:
            static_cast<BCheckBox*>(rec.view)->SetLabel(text.c_str());
            break;
        case RSF_WK_RADIOBUTTON:
            static_cast<BRadioButton*>(rec.view)->SetLabel(text.c_str());
            break;
        case RSF_WK_TEXT:
            static_cast<BStringView*>(rec.view)->SetText(text.c_str());
            break;
        case RSF_WK_HYPERLINK:
            static_cast<RsfLinkView*>(rec.view)->setText(text);
            break;
        case RSF_WK_IMAGE:
            static_cast<RsfImageView*>(rec.view)->setFallback(text);
            break;
        case RSF_WK_TEXTFIELD:
        case RSF_WK_DATEPICKER:
        case RSF_WK_TIMEPICKER: {
            RsfTextFieldView* field = static_cast<RsfTextFieldView*>(rec.view);
            field->SetTextQuiet(text);
            break;
        }
        case RSF_WK_TEXTAREA:
        case RSF_WK_RICHTEXTAREA: {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                BTextView* tv = static_cast<BTextView*>(box->fScroll->Target());
                if (auto* rtv = dynamic_cast<RsfTextView*>(tv))
                    rtv->SetTextQuiet(text);
                else if (tv != nullptr)
                    tv->SetText(text.c_str());
            }
            break;
        }
        case RSF_WK_COMBOBOX: {
            // Handled by dedicated set_text dispatch.
            break;
        }
        default:
            break;
    }
}

static bool rsf_cell_selection_kind(int32_t kind)
{
    switch (kind) {
        case RSF_WK_TEXT:
        case RSF_WK_IMAGE:
        case RSF_WK_HYPERLINK:
        case RSF_WK_CHECKBOX:
        case RSF_WK_RADIOBUTTON:
        case RSF_WK_PROGRESSBAR:
            return true;
        default:
            return false;
    }
}

static rgb_color rsf_cell_default_fg(WidgetRec& rec)
{
    auto it = g_widgets.find(rec.cell_table);
    if (it != g_widgets.end() && it->second.kind == RSF_WK_TABLE) {
        if (it->second.has_fg)
            return it->second.fg;
        if (it->second.has_bg)
            return grid_contrast(it->second.bg);
    }
    return document_fg();
}

static rgb_color rsf_cell_default_bg(WidgetRec& rec)
{
    auto it = g_widgets.find(rec.cell_table);
    if (it != g_widgets.end() && it->second.kind == RSF_WK_TABLE
        && it->second.has_bg)
        return it->second.bg;
    return document_bg();
}

static void apply_colors_to_widget(WidgetRec& rec)
{
    if (rec.view == nullptr)
        return;
    bool cell = rec.cell_table != 0;
    bool cellSel = rec.cell_selected && rsf_cell_selection_kind(rec.kind);
    bool hasFg = cellSel ? true : rec.has_fg;
    bool hasBg = cellSel ? true : rec.has_bg;
    rgb_color fg = cellSel ? rec.cell_sel_fg : rec.fg;
    rgb_color bg = cellSel ? rec.cell_sel_bg : rec.bg;
    switch (rec.kind) {
        case RSF_WK_TEXT: {
            RsfStringView* label = static_cast<RsfStringView*>(rec.view);
            rgb_color textColor = panel_fg();
            if (hasFg)
                textColor = fg;
            else if (hasBg)
                textColor = grid_contrast(bg);
            else if (cell)
                textColor = rsf_cell_default_fg(rec);
            rgb_color viewColor = panel_bg();
            if (hasBg)
                viewColor = bg;
            else if (cell)
                viewColor = B_TRANSPARENT_COLOR;
            label->setColors(textColor, hasBg, viewColor);
            break;
        }
        case RSF_WK_CHECKBOX:
        case RSF_WK_RADIOBUTTON:
        case RSF_WK_BUTTON: {
            BControl* control = static_cast<BControl*>(rec.view);
            control->SetHighColor(hasFg ? fg
                : (hasBg ? grid_contrast(bg) : control_fg()));
            rgb_color viewColor = hasBg ? bg
                : (cell ? rsf_cell_default_bg(rec) : panel_bg());
            control->SetViewColor(viewColor);
            control->SetLowColor(viewColor);
            break;
        }
        case RSF_WK_HYPERLINK:
            static_cast<RsfLinkView*>(rec.view)->setColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_IMAGE:
            static_cast<RsfImageView*>(rec.view)->setColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_HLINE:
        case RSF_WK_VLINE:
            static_cast<RsfLineView*>(rec.view)->setColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_CONTAINER:
        case RSF_WK_SPACER:
            static_cast<RsfPanelView*>(rec.view)->setColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_GROUPBOX:
            static_cast<BBox*>(rec.view)->SetHighColor(hasFg ? fg : panel_fg());
            static_cast<BBox*>(rec.view)->SetViewColor(hasBg ? bg : panel_bg());
            static_cast<BBox*>(rec.view)->SetLowColor(hasBg ? bg : panel_bg());
            break;
        case RSF_WK_TEXTFIELD:
        case RSF_WK_DATEPICKER:
        case RSF_WK_TIMEPICKER:
            static_cast<RsfTextFieldView*>(rec.view)->SetColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_TEXTAREA:
        case RSF_WK_RICHTEXTAREA: {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                BTextView* tv = static_cast<BTextView*>(box->fScroll->Target());
                if (auto* rtv = dynamic_cast<RsfTextView*>(tv))
                    rtv->SetTextColors(hasFg, fg, hasBg, bg);
            }
            break;
        }
        case RSF_WK_COMBOBOX: {
            BMenuField* field = static_cast<BMenuField*>(rec.view);
            field->SetHighColor(hasFg ? fg
                : (hasBg ? grid_contrast(bg) : control_fg()));
            field->SetViewColor(hasBg ? bg : control_bg());
            field->SetLowColor(hasBg ? bg : control_bg());
            break;
        }
        case RSF_WK_LISTBOX: {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            box->SetViewColor(hasBg ? bg : panel_bg());
            if (box->fScroll != nullptr) {
                RsfListView* list = dynamic_cast<RsfListView*>(
                    box->fScroll->Target());
                if (list != nullptr)
                    list->SetColors(hasFg, fg, hasBg, bg);
            }
            break;
        }
        case RSF_WK_SPINBOX:
        case RSF_WK_DOUBLESPINBOX:
            static_cast<RsfSpinBoxView*>(rec.view)->SetColors(hasFg, fg,
                hasBg, bg);
            break;
        case RSF_WK_SCROLLBAR:
            static_cast<RsfScrollBarView*>(rec.view)->fHasFg = hasFg;
            static_cast<RsfScrollBarView*>(rec.view)->fFg = fg;
            static_cast<RsfScrollBarView*>(rec.view)->fHasBg = hasBg;
            static_cast<RsfScrollBarView*>(rec.view)->fBg = bg;
            static_cast<RsfScrollBarView*>(rec.view)->Invalidate();
            break;
        case RSF_WK_PROGRESSBAR: {
            RsfProgressView* bar = static_cast<RsfProgressView*>(rec.view);
            bar->fSelected = cellSel;
            bar->fHasFg = hasFg;
            bar->fFg = fg;
            bar->fHasBg = hasBg;
            bar->fBg = bg;
            bar->Invalidate();
            break;
        }
        case RSF_WK_TABLE:
            static_cast<RsfTableView*>(rec.view)->ApplyColors(hasFg, fg,
                hasBg, bg);
            return;
        case RSF_WK_TREE:
            static_cast<RsfTreeView*>(rec.view)->ApplyColors(hasFg, fg,
                hasBg, bg);
            return;
        default:
            if (hasBg)
                rec.view->SetViewColor(bg);
            if (hasFg)
                rec.view->SetHighColor(fg);
            break;
    }
    rec.view->Invalidate();
}

static bool grid_color_equal(rgb_color a, rgb_color b)
{
    return a.red == b.red && a.green == b.green && a.blue == b.blue
        && a.alpha == b.alpha;
}

static void rsf_apply_cell_selection_state(uint64_t childNode, bool selected,
    rgb_color selectionFg, rgb_color selectionBg)
{
    std::lock_guard<std::recursive_mutex> lock(g_widgets_mutex);
    auto it = g_widgets.find(childNode);
    if (it == g_widgets.end())
        return;
    WidgetRec& rec = it->second;
    bool force = rec.cell_attach_pending;
    bool tableColorsChanged = false;
    auto tit = g_widgets.find(rec.cell_table);
    if (tit != g_widgets.end() && tit->second.kind == RSF_WK_TABLE) {
        WidgetRec& table = tit->second;
        if (!rec.cell_table_colors_valid
            || rec.cell_table_has_fg != table.has_fg
            || rec.cell_table_has_bg != table.has_bg
            || (table.has_fg && !grid_color_equal(rec.cell_table_fg, table.fg))
            || (table.has_bg && !grid_color_equal(rec.cell_table_bg, table.bg))) {
            tableColorsChanged = true;
            rec.cell_table_colors_valid = true;
            rec.cell_table_has_fg = table.has_fg;
            rec.cell_table_has_bg = table.has_bg;
            rec.cell_table_fg = table.fg;
            rec.cell_table_bg = table.bg;
        }
    }
    bool selectionColorsChanged = selected
        && (!grid_color_equal(rec.cell_sel_fg, selectionFg)
            || !grid_color_equal(rec.cell_sel_bg, selectionBg));
    if (!force && !tableColorsChanged && rec.cell_selected == selected
        && !selectionColorsChanged)
        return;
    bool changed = rec.cell_selected != selected;
    rec.cell_selected = selected;
    rec.cell_attach_pending = false;
    rec.cell_sel_fg = selectionFg;
    rec.cell_sel_bg = selectionBg;
    // Re-apply on attach, selection change, selection-colour change, or any
    // table colour change: plain cells without explicit fg/bg still need the
    // effective table default (or selection) colours.
    if (force || changed || selectionColorsChanged || tableColorsChanged)
        apply_colors_to_widget(rec);
}

static bool rsf_widget_visible_for_cell(uint64_t node)
{
    std::lock_guard<std::recursive_mutex> lock(g_widgets_mutex);
    auto it = g_widgets.find(node);
    if (it == g_widgets.end())
        return true;
    return it->second.visible;
}

static void set_enabled_widget(WidgetRec& rec, bool enabled)
{
    rec.enabled = enabled;
    if (rec.view == nullptr)
        return;
    switch (rec.kind) {
        case RSF_WK_BUTTON:
            static_cast<BButton*>(rec.view)->SetEnabled(enabled);
            break;
        case RSF_WK_CHECKBOX:
            static_cast<BCheckBox*>(rec.view)->SetEnabled(enabled);
            break;
        case RSF_WK_RADIOBUTTON:
            static_cast<BRadioButton*>(rec.view)->SetEnabled(enabled);
            break;
        case RSF_WK_SLIDER:
            static_cast<RsfSlider*>(rec.view)->SetEnabledState(enabled);
            break;
        case RSF_WK_LISTBOX:
            static_cast<RsfListView*>(rec.view)->SetEnabledState(enabled);
            break;
        case RSF_WK_TEXTFIELD:
        case RSF_WK_DATEPICKER:
        case RSF_WK_TIMEPICKER:
            static_cast<RsfTextFieldView*>(rec.view)->SetEnabledState(enabled);
            break;
        case RSF_WK_TEXTAREA:
        case RSF_WK_RICHTEXTAREA: {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                BTextView* tv = static_cast<BTextView*>(box->fScroll->Target());
                if (auto* rtv = dynamic_cast<RsfTextView*>(tv))
                    rtv->SetEnabledState(enabled);
            }
            break;
        }
        case RSF_WK_SPINBOX:
        case RSF_WK_DOUBLESPINBOX:
            static_cast<RsfSpinBoxView*>(rec.view)->SetEnabledState(enabled);
            break;
        case RSF_WK_SCROLLBAR:
            static_cast<RsfScrollBarView*>(rec.view)->fEnabled = enabled;
            static_cast<RsfScrollBarView*>(rec.view)->Invalidate();
            break;
        case RSF_WK_TABBAR:
            static_cast<RsfTabBarView*>(rec.view)->fEnabled = enabled;
            static_cast<RsfTabBarView*>(rec.view)->Invalidate();
            break;
        case RSF_WK_HYPERLINK:
            static_cast<RsfLinkView*>(rec.view)->fEnabled = enabled;
            static_cast<RsfLinkView*>(rec.view)->Invalidate();
            break;
        case RSF_WK_COMBOBOX:
            static_cast<BMenuField*>(rec.view)->SetEnabled(enabled);
            break;
        default:
            break;
    }
}

static void apply_align_widget(WidgetRec& rec, int32_t align)
{
    rec.align = align;
    if (rec.view == nullptr)
        return;
    alignment value = B_ALIGN_LEFT;
    if (align == 1)
        value = B_ALIGN_RIGHT;
    else if (align == 2)
        value = B_ALIGN_CENTER;
    switch (rec.kind) {
        case RSF_WK_TEXT:
            static_cast<BStringView*>(rec.view)->SetAlignment(value);
            break;
        case RSF_WK_HYPERLINK:
            static_cast<RsfLinkView*>(rec.view)->setAlign(align);
            break;
        case RSF_WK_IMAGE:
            static_cast<RsfImageView*>(rec.view)->setAlign(align);
            break;
        default:
            break;
    }
}

static void combo_set_index(WidgetRec& rec, int32_t index)
{
    if (rec.view == nullptr)
        return;
    BMenuField* field = static_cast<BMenuField*>(rec.view);
    BPopUpMenu* menu = static_cast<BPopUpMenu*>(field->Menu());
    if (menu == nullptr)
        return;
    int32_t count = menu->CountItems();
    if (count <= 0)
        return;
    index = std::clamp(index, 0, count - 1);
    rec.selected_index = index;
    rec.text = rec.options.empty() ? "" : rec.options[(size_t)index];
    for (int32_t i = 0; i < count; ++i) {
        BMenuItem* item = menu->ItemAt(i);
        if (item != nullptr)
            item->SetMarked(i == index);
    }
    menu->SetLabelFromMarked(true);
    menu->Invalidate();
    field->Invalidate();
}

static void combo_set_text(WidgetRec& rec, const std::string& text)
{
    if (rec.options.empty())
        return;
    for (size_t i = 0; i < rec.options.size(); ++i) {
        if (rec.options[i] == text) {
            combo_set_index(rec, (int32_t)i);
            return;
        }
    }
}

static void attach_cell_widget(uint64_t table, uint64_t child, int32_t row,
    int32_t column)
{
    std::lock_guard<std::recursive_mutex> lock(g_widgets_mutex);
    auto tit = g_widgets.find(table);
    auto cit = g_widgets.find(child);
    if (tit == g_widgets.end() || cit == g_widgets.end())
        return;
    if (tit->second.kind != RSF_WK_TABLE || tit->second.view == nullptr
        || cit->second.view == nullptr)
        return;
    RsfTableView* table_view = static_cast<RsfTableView*>(tit->second.view);
    cit->second.cell_table = table;
    cit->second.cell_row = row;
    cit->second.cell_column = column;
    // Moving the view into the cell host resets BView's inherited colours, so
    // re-apply explicit/selection colours once it is attached there.
    cit->second.cell_attach_pending = true;
    table_view->AttachCell(child, cit->second.view, cit->second.kind, row,
        column);
}

// ---------------------------------------------------------------------------
// Context popup menu tracking
// ---------------------------------------------------------------------------

class RsfPickMenuItem : public BMenuItem {
public:
    RsfPickMenuItem(const char* label, int32_t topIndex, int32_t checked,
        BBitmap* icon)
        : BMenuItem(label, new BMessage('rspm')),
          fTopIndex(topIndex), fIcon(icon), fCheckable(checked >= 0),
          fChecked(checked == 1)
    {
        if (fCheckable)
            SetMarked(fChecked);
    }

    ~RsfPickMenuItem() override
    {
        delete fIcon;
    }

    int32_t fTopIndex;
    BBitmap* fIcon;
    bool fCheckable;
    bool fChecked;

    void GetContentSize(float* width, float* height) override
    {
        BMenuItem::GetContentSize(width, height);
        if (fIcon != nullptr && width != nullptr)
            *width += 20.0f;
    }

    void DrawContent() override
    {
        if (fIcon == nullptr || !fIcon->IsValid()) {
            BMenuItem::DrawContent();
            return;
        }
        BMenu* menu = Menu();
        if (menu == nullptr) {
            BMenuItem::DrawContent();
            return;
        }
        BPoint loc = ContentLocation();
        bool selected = IsSelected();
        menu->SetDrawingMode(B_OP_ALPHA);
        menu->SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
        menu->DrawBitmap(fIcon, fIcon->Bounds(),
            BRect(loc.x, loc.y - 1.0f, loc.x + 15.0f, loc.y + 14.0f));
        menu->SetDrawingMode(B_OP_COPY);
        BFont font(*be_plain_font);
        menu->SetFont(&font);
        font_height fh{};
        font.GetHeight(&fh);
        rgb_color color = ui_color(selected ? B_MENU_SELECTED_ITEM_TEXT_COLOR
            : B_MENU_ITEM_TEXT_COLOR);
        menu->SetHighColor(color);
        menu->DrawString(Label(), BPoint(loc.x + 20.0f, loc.y + fh.ascent));
    }

    status_t Invoke(BMessage* message = nullptr) override
    {
        (void)message;
        if (fCheckable) {
            fChecked = !fChecked;
            SetMarked(fChecked);
        }
        return B_OK;
    }
};

class RsfPopUpMenu : public BPopUpMenu {
public:
    RsfPopUpMenu(const char* name, bool radioMode, bool labelFromMarked)
        : BPopUpMenu(name, radioMode, labelFromMarked)
    {
    }

    void CancelTracking() { Hide(); }
};

struct RsfPopupState {
    RsfPopUpMenu* menu = nullptr;
    BPoint where;
    std::mutex mutex;
    bool done = false;
    int32_t index = -1;
    thread_id thread = -1;
    std::atomic<bool> cancelRequested{false};

    ~RsfPopupState()
    {
        delete menu;
        menu = nullptr;
    }
};

struct RsfPopupThreadData {
    std::shared_ptr<RsfPopupState> state;
};

static int32_t rsf_popup_track_thread(void* data)
{
    RsfPopupThreadData* threadData = static_cast<RsfPopupThreadData*>(data);
    if (threadData == nullptr)
        return 0;
    std::shared_ptr<RsfPopupState> state = threadData->state;
    BMenuItem* selected = nullptr;
    if (state->menu != nullptr && !state->cancelRequested.load())
        selected = state->menu->Go(state->where, false, false);
    int32_t index = -1;
    if (RsfPickMenuItem* pick = dynamic_cast<RsfPickMenuItem*>(selected))
        index = pick->fTopIndex;
    {
        std::lock_guard<std::mutex> lock(state->mutex);
        state->index = index;
        state->done = true;
    }
    delete threadData;
    return 0;
}

// Cancel a popup that may still be inside BMenu::Go(), then join its helper
// thread before the state/menu are destroyed.
static void rsf_cancel_and_join_popup(
    const std::shared_ptr<RsfPopupState>& state)
{
    if (!state)
        return;
    state->cancelRequested.store(true);
    for (;;) {
        bool done = false;
        {
            std::lock_guard<std::mutex> lock(state->mutex);
            done = state->done;
        }
        if (done)
            break;
        if (state->menu != nullptr)
            state->menu->CancelTracking();
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    if (state->thread >= 0) {
        thread_id tid = state->thread;
        state->thread = -1;
        status_t unused = B_OK;
        while (wait_for_thread(tid, &unused) == B_INTERRUPTED) {
        }
    }
}

static void rsf_join_popup_thread(const std::shared_ptr<RsfPopupState>& state)
{
    if (!state)
        return;
    if (state->thread >= 0) {
        thread_id tid = state->thread;
        state->thread = -1;
        status_t unused = B_OK;
        while (wait_for_thread(tid, &unused) == B_INTERRUPTED) {
        }
    }
}

static std::unordered_map<uint64_t, std::shared_ptr<RsfPopupState>> g_popups;

static int32_t rsf_capture_window_to_png(uint64_t handle, const char* path)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end() || path == nullptr || path[0] == '\0')
        return 0;
    RsfWindow* window = it->second;
    BRect contentRect;
    if (window->LockWithTimeout(3000000) == B_OK) {
        contentRect = window->ConvertToScreen(window->Bounds());
        window->Unlock();
    } else {
        return 0;
    }
    int32_t width = (int32_t)std::lround(contentRect.Width()) + 1;
    int32_t height = (int32_t)std::lround(contentRect.Height()) + 1;
    if (width <= 0 || height <= 0)
        return 0;
    BBitmap* bitmap = new BBitmap(BRect(0, 0, width - 1, height - 1),
        B_RGBA32);
    if (bitmap->InitCheck() != B_OK) {
        delete bitmap;
        return 0;
    }
    BScreen screen;
    if (!screen.IsValid()) {
        delete bitmap;
        return 0;
    }
    BRect frame = contentRect;
    status_t status = screen.ReadBitmap(bitmap, false, &frame);
    if (status != B_OK) {
        delete bitmap;
        return 0;
    }
    BFile file(path, B_WRITE_ONLY | B_CREATE_FILE | B_ERASE_FILE);
    if (file.InitCheck() != B_OK) {
        delete bitmap;
        return 0;
    }
    BTranslatorRoster* roster = BTranslatorRoster::Default();
    if (roster == nullptr) {
        delete bitmap;
        return 0;
    }
    BBitmapStream stream(bitmap);
    status = roster->Translate(&stream, nullptr, nullptr, &file,
        B_PNG_FORMAT);
    BBitmap* detached = nullptr;
    stream.DetachBitmap(&detached);
    delete detached;
    return status == B_OK ? 1 : 0;
}

static void rsf_cleanup_window_widgets_locked(RsfWindow* window)
{
    std::vector<std::pair<uint64_t, BBitmap*>> icons;
    std::vector<uint64_t> removedNodes;
    {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        for (auto wit = g_widgets.begin(); wit != g_widgets.end();) {
            if (wit->second.window == window) {
                removedNodes.push_back(wit->first);
                if (wit->second.icon != nullptr) {
                    WidgetRec& rec = wit->second;
                    if (rec.view != nullptr) {
                        if (rec.kind == RSF_WK_BUTTON)
                            static_cast<BButton*>(rec.view)->SetIcon(nullptr);
                        else if (rec.kind == RSF_WK_CHECKBOX)
                            static_cast<BCheckBox*>(rec.view)->SetIcon(nullptr);
                        else if (rec.kind == RSF_WK_RADIOBUTTON)
                            static_cast<BRadioButton*>(rec.view)->SetIcon(nullptr);
                    }
                    icons.push_back({wit->first, rec.icon});
                }
                wit = g_widgets.erase(wit);
            } else {
                ++wit;
            }
        }
    }
    {
        std::lock_guard<std::mutex> sl(g_shortcut_mutex);
        for (uint64_t node : removedNodes) {
            g_widget_shortcuts.erase(node);
            for (auto vit = g_view_nodes.begin(); vit != g_view_nodes.end();) {
                if (vit->second == node)
                    vit = g_view_nodes.erase(vit);
                else
                    ++vit;
            }
        }
        uint64_t handle = window->Handle();
        g_window_shortcuts.erase(handle);
        g_chrome_accels.erase(handle);
    }
    {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        for (auto pit = g_pending_cells.begin(); pit != g_pending_cells.end();) {
            bool remove = false;
            for (uint64_t node : removedNodes) {
                if (pit->first == node || pit->second.table == node) {
                    remove = true;
                    break;
                }
            }
            if (remove)
                pit = g_pending_cells.erase(pit);
            else
                ++pit;
        }
    }
    for (auto nit = g_node_windows.begin(); nit != g_node_windows.end();) {
        if (nit->second == window)
            nit = g_node_windows.erase(nit);
        else
            ++nit;
    }
    for (auto& kv : g_windows) {
        if (kv.second != nullptr && kv.second->fModalParent == window)
            kv.second->fModalParent = nullptr;
    }
    for (auto& entry : icons)
        delete entry.second;
}

// ---------------------------------------------------------------------------
// C ABI implementation
// ---------------------------------------------------------------------------

} // namespace

extern "C" {

void rsf_haiku_init(void)
{
    if (g_app == nullptr)
        g_app = new RsfApplication();
}

uint64_t rsf_haiku_create_main_window(void)
{
    if (g_app == nullptr)
        rsf_haiku_init();
    RsfWindow* window = new RsfWindow(BRect(100, 100, 500, 400), "rsfusion",
        B_TITLED_WINDOW_LOOK, B_NORMAL_WINDOW_FEEL, 0, true, 0);
    uint64_t handle = window_handle_of(window);
    g_windows[handle] = window;
    return handle;
}

uint64_t rsf_haiku_create_dialog_window(void)
{
    if (g_app == nullptr)
        rsf_haiku_init();
    RsfWindow* window = new RsfWindow(BRect(180, 150, 480, 350), "",
        B_TITLED_WINDOW_LOOK, B_MODAL_APP_WINDOW_FEEL,
        B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_NOT_MINIMIZABLE, false, 0);
    uint64_t handle = window_handle_of(window);
    g_windows[handle] = window;
    return handle;
}

void rsf_haiku_bind_window_node(uint64_t handle, uint64_t node)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    RsfWindow* window = it->second;
    if (window->fNode != 0)
        g_node_windows.erase(window->fNode);
    window->fNode = node;
    if (window->fContent != nullptr)
        window->fContent->fNode = node;
    if (node != 0)
        g_node_windows[node] = window;
}

void rsf_haiku_destroy_window(uint64_t handle)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    RsfWindow* window = it->second;
    bool shown = window->fShown;
    if (shown) {
        if (window->LockWithTimeout(3000000) != B_OK) {
            // Never call unlocked Quit on timeout; leave map entry for a later
            // shutdown attempt rather than corrupting the window thread.
            return;
        }
        rsf_cleanup_window_widgets_locked(window);
        g_windows.erase(handle);
        window->Quit();
    } else {
        rsf_cleanup_window_widgets_locked(window);
        g_windows.erase(handle);
        delete window;
    }
}

void rsf_haiku_show_window(uint64_t handle)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    RsfWindow* window = it->second;
    if (!window->fShown) {
        if (window->fModalParent != nullptr) {
            // Dialogs are created at a placeholder size and only reach their
            // final content size just before showing, so center now rather
            // than before the resize.
            rsf_center_modal_window(window, window->fModalParent, true);
        } else {
            rsf_clamp_window_position(window);
        }
        window->Show();
        window->fShown = true;
        window->fVisible = true;
    } else if (!window->fVisible) {
        rsf_clamp_window_position(window);
        window->Show();
        window->fVisible = true;
    }
    if (window->LockWithTimeout(3000000) == B_OK) {
        if (window->fContent != nullptr)
            window->fContent->MakeFocus(true);
        window->Activate(true);
        window->Unlock();
    }
}

void rsf_haiku_hide_window(uint64_t handle)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    with_window(it->second, [](RsfWindow* window) {
        if (window->fVisible) {
            window->Hide();
            window->fVisible = false;
        }
    });
}

void rsf_haiku_set_window_title(uint64_t handle, const char* title)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    with_window(it->second, [&](RsfWindow* window) {
        window->SetTitle(title != nullptr ? title : "");
    });
}

void rsf_haiku_resize_window(uint64_t handle, int32_t width, int32_t height)
{
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    int32_t w = std::max(1, width);
    int32_t h = std::max(1, height);
    with_window(it->second, [&](RsfWindow* window) {
        window->ResizeForContent(w, h);
    });
}

void rsf_haiku_set_window_min_size(uint64_t handle, int32_t minWidth,
    int32_t minHeight, int32_t* outWidth, int32_t* outHeight)
{
    if (outWidth != nullptr)
        *outWidth = 0;
    if (outHeight != nullptr)
        *outHeight = 0;
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return;
    int32_t minW = std::max(0, minWidth);
    int32_t minH = std::max(0, minHeight);
    with_window(it->second, [&](RsfWindow* window) {
        int32_t sideW = 0, sideH = 0, barsW = 0, barsH = 0;
        window->ChromeMetrics(sideW, sideH, barsW, barsH);
        int32_t outerMinW = std::max(minW + sideW, barsW);
        int32_t outerMinH = barsH + std::max(minH, sideH);
        int32_t extraW = std::max(0, outerMinW - minW);
        int32_t extraH = std::max(0, outerMinH - minH);
        window->SetSizeLimits((float)(minW + extraW), 100000.0f,
            (float)(minH + extraH), 100000.0f);
        int32_t currentW = window->fContent != nullptr
            ? (int32_t)std::lround(window->fContent->Bounds().Width())
            : window->fDesiredContentW;
        int32_t currentH = window->fContent != nullptr
            ? (int32_t)std::lround(window->fContent->Bounds().Height())
            : window->fDesiredContentH;
        if (currentW < minW || currentH < minH) {
            window->ResizeForContent(std::max(currentW, minW),
                std::max(currentH, minH));
        }
        if (outWidth != nullptr) {
            *outWidth = window->fContent != nullptr
                ? (int32_t)std::lround(window->fContent->Bounds().Width())
                : window->fDesiredContentW;
        }
        if (outHeight != nullptr) {
            *outHeight = window->fContent != nullptr
                ? (int32_t)std::lround(window->fContent->Bounds().Height())
                : window->fDesiredContentH;
        }
    });
}

int32_t rsf_haiku_window_content_size(uint64_t handle, int32_t* outWidth,
    int32_t* outHeight)
{
    if (outWidth != nullptr)
        *outWidth = 0;
    if (outHeight != nullptr)
        *outHeight = 0;
    auto it = g_windows.find(handle);
    if (it == g_windows.end())
        return 0;
    bool ok = with_window(it->second, [&](RsfWindow* window) {
        if (window->fContent != nullptr) {
            BRect content = window->fContent->Bounds();
            if (outWidth != nullptr)
                *outWidth = (int32_t)std::lround(content.Width());
            if (outHeight != nullptr)
                *outHeight = (int32_t)std::lround(content.Height());
        } else {
            if (outWidth != nullptr)
                *outWidth = (int32_t)std::lround(window->Bounds().Width());
            if (outHeight != nullptr)
                *outHeight = (int32_t)std::lround(window->Bounds().Height());
        }
    });
    return ok ? 1 : 0;
}

int32_t rsf_haiku_create_widget(uint64_t node, uint64_t windowHandle,
    int32_t kind)
{
    auto wit = g_windows.find(windowHandle);
    if (wit == g_windows.end())
        return 0;
    RsfWindow* window = wit->second;
    bool created = false;
    bool ok = with_window(window, [&](RsfWindow* w) {
        {
            std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
            if (g_widgets.find(node) != g_widgets.end())
                return;
        }
        BView* view = nullptr;
        switch (kind) {
            case RSF_WK_BUTTON:
                view = new RsfButton(node, windowHandle);
                break;
            case RSF_WK_CHECKBOX:
                view = new RsfCheckBox(node, windowHandle);
                break;
            case RSF_WK_RADIOBUTTON:
                view = new RsfRadioButton(node, windowHandle);
                break;
            case RSF_WK_TEXT: {
                RsfStringView* label = new RsfStringView();
                label->SetViewColor(panel_bg());
                label->SetLowColor(panel_bg());
                label->SetHighColor(panel_fg());
                view = label;
                break;
            }
            case RSF_WK_TABLE:
                view = new RsfTableView(BRect(0, 0, 0, 0), node, windowHandle);
                break;
            case RSF_WK_TREE:
                view = new RsfTreeView(BRect(0, 0, 0, 0), node, windowHandle);
                break;
            case RSF_WK_HYPERLINK:
                view = new RsfLinkView(node, windowHandle);
                break;
            case RSF_WK_IMAGE:
                view = new RsfImageView(node, windowHandle);
                break;
            case RSF_WK_HLINE:
                view = new RsfLineView(node, windowHandle, true);
                break;
            case RSF_WK_VLINE:
                view = new RsfLineView(node, windowHandle, false);
                break;
            case RSF_WK_CONTAINER:
                view = new RsfPanelView(node, windowHandle, true);
                break;
            case RSF_WK_SPACER:
                view = new RsfPanelView(node, windowHandle, false);
                break;
            case RSF_WK_GROUPBOX: {
                BBox* box = new BBox(BRect(0, 0, 0, 0), "rsfusion-group",
                    B_FOLLOW_NONE, B_WILL_DRAW | B_FRAME_EVENTS,
                    B_FANCY_BORDER);
                box->SetViewColor(panel_bg());
                view = box;
                break;
            }
            case RSF_WK_TEXTFIELD:
            case RSF_WK_DATEPICKER:
            case RSF_WK_TIMEPICKER:
                view = new RsfTextFieldView(BRect(0, 0, 0, 0), node,
                    windowHandle, true);
                break;
            case RSF_WK_TEXTAREA: {
                RsfTextView* tv = new RsfTextView(BRect(0, 0, 0, 0), node,
                    windowHandle, false, false);
                view = new RsfScrollBox(BRect(0, 0, 0, 0), node, windowHandle,
                    tv, false);
                break;
            }
            case RSF_WK_RICHTEXTAREA: {
                RsfRichTextView* tv = new RsfRichTextView(BRect(0, 0, 0, 0),
                    node, windowHandle);
                view = new RsfScrollBox(BRect(0, 0, 0, 0), node, windowHandle,
                    tv, true);
                break;
            }
            case RSF_WK_COMBOBOX: {
                BPopUpMenu* menu = new BPopUpMenu("rsfusion-combo", false, true);
                menu->SetLabelFromMarked(true);
                BMenuField* field = new BMenuField(BRect(0, 0, 0, 0),
                    "rsfusion-combo", "", menu, B_FOLLOW_NONE,
                    B_WILL_DRAW | B_NAVIGABLE);
                field->SetDivider(0.0f);
                field->SetViewColor(control_bg());
                view = field;
                break;
            }
            case RSF_WK_LISTBOX: {
                RsfListView* list = new RsfListView(BRect(0, 0, 0, 0), node,
                    windowHandle);
                view = new RsfScrollBox(BRect(0, 0, 0, 0), node, windowHandle,
                    list, false);
                break;
            }
            case RSF_WK_SLIDER:
                view = new RsfSlider(node, windowHandle);
                break;
            case RSF_WK_SPINBOX:
            case RSF_WK_DOUBLESPINBOX:
                view = new RsfSpinBoxView(BRect(0, 0, 0, 0), node,
                    windowHandle, kind == RSF_WK_DOUBLESPINBOX);
                break;
            case RSF_WK_PROGRESSBAR:
                view = new RsfProgressView(BRect(0, 0, 0, 0), node,
                    windowHandle);
                break;
            case RSF_WK_SCROLLBAR:
                view = new RsfScrollBarView(BRect(0, 0, 0, 0), node,
                    windowHandle, false);
                break;
            case RSF_WK_TABBAR:
                view = new RsfTabBarView(BRect(0, 0, 0, 0), node,
                    windowHandle);
                break;
            case RSF_WK_SPLITTER:
                view = new RsfSplitterView(BRect(0, 0, 0, 0), node,
                    windowHandle, true);
                break;
            case RSF_WK_SELFDRAWN:
                view = new RsfCanvasView(node, windowHandle);
                break;
            default:
                view = new RsfPanelView(node, windowHandle, false);
                break;
        }
        if (view == nullptr)
            return;
        view->SetResizingMode(B_FOLLOW_NONE);
        w->fContent->AddChild(view);
        {
            std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
            WidgetRec rec;
            rec.view = view;
            rec.window = w;
            rec.kind = kind;
            g_widgets[node] = rec;
            {
                std::lock_guard<std::mutex> sl(g_shortcut_mutex);
                g_view_nodes[view] = node;
            }
            auto pendingSelf = g_pending_cells.find(node);
            if (pendingSelf != g_pending_cells.end()) {
                PendingCellInfo info = pendingSelf->second;
                g_pending_cells.erase(pendingSelf);
                attach_cell_widget(info.table, node, info.row, info.column);
            }
            if (kind == RSF_WK_TABLE) {
                std::vector<uint64_t> pendingTables;
                for (const auto& kv : g_pending_cells) {
                    if (kv.second.table == node)
                        pendingTables.push_back(kv.first);
                }
                for (uint64_t child : pendingTables) {
                    auto pendingChild = g_pending_cells.find(child);
                    if (pendingChild == g_pending_cells.end())
                        continue;
                    PendingCellInfo info = pendingChild->second;
                    g_pending_cells.erase(pendingChild);
                    attach_cell_widget(node, child, info.row, info.column);
                }
            }
        }
        created = true;
    });
    return (ok && created) ? 1 : 0;
}

void rsf_haiku_destroy_widget(uint64_t node)
{
    RsfWindow* window = nullptr;
    WidgetRec snapshot;
    bool found = false;
    {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        auto it = g_widgets.find(node);
        if (it == g_widgets.end())
            return;
        window = it->second.window;
        snapshot = it->second;
        found = true;
    }
    if (!found)
        return;
    if (window == nullptr)
        return;
    with_window(window, [&](RsfWindow* w) {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        auto it = g_widgets.find(node);
        if (it == g_widgets.end())
            return;
        WidgetRec rec = it->second;
        if (rec.view != nullptr) {
            if (rec.kind == RSF_WK_TABLE) {
                static_cast<RsfTableView*>(rec.view)
                    ->DetachAllCells(w->fContent);
            }
            if (rec.cell_table != 0) {
                auto tit = g_widgets.find(rec.cell_table);
                if (tit != g_widgets.end()
                    && tit->second.kind == RSF_WK_TABLE
                    && tit->second.view != nullptr) {
                    static_cast<RsfTableView*>(tit->second.view)
                        ->DetachCell(node);
                }
            }
            if (rec.kind == RSF_WK_BUTTON
                && w->fDefaultButton == static_cast<BButton*>(rec.view)) {
                w->SetDefaultButton(nullptr);
                w->fDefaultButton = nullptr;
            }
            {
                std::lock_guard<std::mutex> sl(g_shortcut_mutex);
                g_view_nodes.erase(rec.view);
                g_widget_shortcuts.erase(node);
            }
            if (rec.view->Parent() != nullptr)
                rec.view->RemoveSelf();
            delete rec.view;
        }
        for (auto pit = g_pending_cells.begin(); pit != g_pending_cells.end();) {
            if (pit->first == node || pit->second.table == node)
                pit = g_pending_cells.erase(pit);
            else
                ++pit;
        }
        g_widgets.erase(it);
        delete rec.icon;
        rec.icon = nullptr;
    });
}

void rsf_haiku_set_text(uint64_t node, const char* text)
{
    std::string value = text != nullptr ? text : "";
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_COMBOBOX) {
            rec.text = value;
            combo_set_text(rec, value);
            return;
        }
        apply_text_to_widget(rec, value);
    });
}

void rsf_haiku_set_title(uint64_t node, const char* title)
{
    std::string value = title != nullptr ? title : "";
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.text = value;
        if (rec.kind == RSF_WK_GROUPBOX && rec.view != nullptr)
            static_cast<BBox*>(rec.view)->SetLabel(value.c_str());
    });
}

void rsf_haiku_set_href(uint64_t node, const char* href)
{
    std::string value = href != nullptr ? href : "";
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.href = value;
        if (rec.kind == RSF_WK_HYPERLINK && rec.view != nullptr)
            static_cast<RsfLinkView*>(rec.view)->fHref = rec.href;
    });
}

void rsf_haiku_set_placeholder(uint64_t node, const char* text)
{
    std::string value = text != nullptr ? text : "";
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.placeholder = value;
        switch (rec.kind) {
            case RSF_WK_TEXTFIELD:
            case RSF_WK_DATEPICKER:
            case RSF_WK_TIMEPICKER:
                static_cast<RsfTextFieldView*>(rec.view)->SetPlaceholder(value);
                break;
            case RSF_WK_TEXTAREA:
            case RSF_WK_RICHTEXTAREA: {
                RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
                if (box->fScroll != nullptr) {
                    BTextView* tv = static_cast<BTextView*>(
                        box->fScroll->Target());
                    if (auto* rtv = dynamic_cast<RsfTextView*>(tv))
                        rtv->SetPlaceholder(value);
                }
                break;
            }
            default:
                break;
        }
    });
}

void rsf_haiku_set_password(uint64_t node, int32_t password)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.password = password != 0;
        if (rec.kind == RSF_WK_TEXTFIELD)
            static_cast<RsfTextFieldView*>(rec.view)->SetPassword(password != 0);
    });
}

void rsf_haiku_set_sel_range(uint64_t node, int32_t startByte,
    int32_t endByte)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_TEXTFIELD)
            static_cast<RsfTextFieldView*>(rec.view)->SetSelRange(startByte,
                endByte);
    });
}

void rsf_haiku_set_enabled(uint64_t node, int32_t enabled)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        set_enabled_widget(rec, enabled != 0);
    });
}

void rsf_haiku_set_visible(uint64_t node, int32_t visible)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.visible = visible != 0;
        if (rec.cell_table != 0) {
            auto tit = g_widgets.find(rec.cell_table);
            if (tit != g_widgets.end() && tit->second.view != nullptr
                && tit->second.kind == RSF_WK_TABLE) {
                static_cast<RsfTableView*>(tit->second.view)->SetCellVisible(
                    node, rec.visible);
            }
            return;
        }
        rsf_set_view_shown(rec.view, rec.visible);
    });
}

void rsf_haiku_set_geometry(uint64_t node, int32_t x, int32_t y,
    int32_t width, int32_t height)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.cell_table != 0 || rec.view == nullptr)
            return;
        rec.view->MoveTo((float)x, (float)y);
        rec.view->ResizeTo((float)std::max(0, width),
            (float)std::max(0, height));
        if (rec.kind == RSF_WK_TABLE)
            static_cast<RsfTableView*>(rec.view)->ComputeLayout();
        else if (rec.kind == RSF_WK_TREE)
            static_cast<RsfTreeView*>(rec.view)->ComputeLayout();
    });
}

void rsf_haiku_set_align(uint64_t node, int32_t align)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        apply_align_widget(rec, align);
    });
}

void rsf_haiku_set_colors(uint64_t node, int32_t hasFg, int32_t fr, int32_t fg,
    int32_t fb, int32_t hasBg, int32_t br, int32_t bg, int32_t bb)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.has_fg = hasFg != 0;
        rec.fg = make_color(fr, fg, fb);
        rec.has_bg = hasBg != 0;
        rec.bg = make_color(br, bg, bb);
        apply_colors_to_widget(rec);
    });
}

void rsf_haiku_set_flat(uint64_t node, int32_t flat)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_BUTTON)
            static_cast<BButton*>(rec.view)->SetFlat(flat != 0);
    });
}

void rsf_haiku_set_down(uint64_t node, int32_t down)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_BUTTON)
            static_cast<BButton*>(rec.view)->SetValue(down ? 1 : 0);
    });
}

void rsf_haiku_set_default(uint64_t node, int32_t isDefault)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        if (rec.kind != RSF_WK_BUTTON)
            return;
        rec.default_button = isDefault != 0;
        BButton* button = static_cast<BButton*>(rec.view);
        if (isDefault != 0) {
            window->SetDefaultButton(button);
            window->fDefaultButton = button;
        } else if (window->fDefaultButton == button) {
            window->SetDefaultButton(nullptr);
            window->fDefaultButton = nullptr;
        }
    });
}

void rsf_haiku_set_tooltip(uint64_t node, const char* text)
{
    std::string value = text != nullptr ? text : "";
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.view != nullptr)
            rec.view->SetToolTip(value.c_str());
    });
}

void rsf_haiku_set_checked(uint64_t node, int32_t checked)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_CHECKBOX)
            static_cast<RsfCheckBox*>(rec.view)->SetCheckedQuiet(checked != 0);
        else if (rec.kind == RSF_WK_RADIOBUTTON)
            static_cast<RsfRadioButton*>(rec.view)->SetCheckedQuiet(checked != 0);
    });
}

void rsf_haiku_set_widget_icon(uint64_t node, const uint8_t* data, int32_t len,
    int32_t size)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_BUTTON && rec.kind != RSF_WK_CHECKBOX
            && rec.kind != RSF_WK_RADIOBUTTON) {
            return;
        }
        BBitmap* decoded = decode_png(data, len);
        BBitmap* scaled = decoded != nullptr ? scale_bitmap(decoded, size)
            : nullptr;
        delete decoded;
        if (rec.kind == RSF_WK_BUTTON)
            static_cast<BButton*>(rec.view)->SetIcon(nullptr);
        else if (rec.kind == RSF_WK_CHECKBOX)
            static_cast<BCheckBox*>(rec.view)->SetIcon(nullptr);
        else
            static_cast<BRadioButton*>(rec.view)->SetIcon(nullptr);
        delete rec.icon;
        rec.icon = scaled;
        if (rec.icon != nullptr) {
            if (rec.kind == RSF_WK_BUTTON)
                static_cast<BButton*>(rec.view)->SetIcon(rec.icon);
            else if (rec.kind == RSF_WK_CHECKBOX)
                static_cast<BCheckBox*>(rec.view)->SetIcon(rec.icon);
            else
                static_cast<BRadioButton*>(rec.view)->SetIcon(rec.icon);
        }
        rec.view->Invalidate();
    });
}

void rsf_haiku_set_leading_icon(uint64_t node, const uint8_t* data, int32_t len)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        BBitmap* decoded = decode_png(data, len);
        if (rec.kind == RSF_WK_TEXTFIELD) {
            static_cast<RsfTextFieldView*>(rec.view)
                ->SetLeadingIcon(decoded);
        } else {
            delete decoded;
        }
    });
}

void rsf_haiku_set_image(uint64_t node, const uint8_t* data, int32_t len)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        BBitmap* decoded = decode_png(data, len);
        if (rec.kind == RSF_WK_IMAGE) {
            static_cast<RsfImageView*>(rec.view)->setBitmap(decoded);
        } else {
            delete decoded;
        }
    });
}

static std::vector<std::string> parse_spans(const char* text, int32_t textLen,
    const int32_t* spans, int32_t count)
{
    std::vector<std::string> result;
    if (textLen < 0 || spans == nullptr || count <= 0
        || count > std::numeric_limits<int32_t>::max() / 2)
        return result;
    if (text == nullptr && textLen > 0)
        return result;
    result.reserve((size_t)count);
    for (int32_t i = 0; i < count; ++i) {
        int64_t off = spans[i * 2];
        int64_t len = spans[i * 2 + 1];
        if (off < 0 || len < 0 || off > (int64_t)textLen
            || len > (int64_t)textLen - off
            || (len > 0 && text == nullptr)) {
            result.emplace_back();
            continue;
        }
        result.emplace_back(text + off, (size_t)len);
    }
    return result;
}

void rsf_haiku_set_options(uint64_t node, const char* text, int32_t textLen,
    const int32_t* spans, int32_t count)
{
    std::vector<std::string> options = parse_spans(text, textLen, spans, count);
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        rec.options = options;
        if (rec.kind == RSF_WK_LISTBOX) {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                RsfListView* list = dynamic_cast<RsfListView*>(
                    box->fScroll->Target());
                if (list != nullptr) {
                    list->SetOptions(options);
                    if (!rec.selection.empty())
                        list->SetSelectionRows(rec.selection.data(),
                            (int32_t)rec.selection.size());
                }
            }
        } else if (rec.kind == RSF_WK_COMBOBOX) {
            BMenuField* field = static_cast<BMenuField*>(rec.view);
            BPopUpMenu* menu = static_cast<BPopUpMenu*>(field->Menu());
            if (menu != nullptr) {
                menu->RemoveItems(0, menu->CountItems(), true);
                for (size_t i = 0; i < options.size(); ++i) {
                    RsfMenuItem* item = new RsfMenuItem(options[i].c_str(),
                        node, window->Handle(), (int32_t)i);
                    menu->AddItem(item);
                }
                menu->SetLabelFromMarked(true);
                int32_t selected = 0;
                if (!rec.text.empty()) {
                    auto found = std::find(options.begin(), options.end(),
                        rec.text);
                    if (found != options.end())
                        selected = (int32_t)(found - options.begin());
                }
                if (!options.empty())
                    combo_set_index(rec, selected);
                else
                    field->Invalidate();
            }
        }
    });
}

void rsf_haiku_set_tabs(uint64_t node, const char* text, int32_t textLen,
    const int32_t* spans, int32_t count)
{
    std::vector<std::string> tabs = parse_spans(text, textLen, spans, count);
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.tabs = tabs;
        if (rec.kind == RSF_WK_TABBAR) {
            RsfTabBarView* bar = static_cast<RsfTabBarView*>(rec.view);
            bar->fTabs = tabs;
            int32_t selected = rec.selected_index;
            if (!tabs.empty())
                selected = std::clamp(selected, 0, (int32_t)tabs.size() - 1);
            else
                selected = 0;
            bar->fSelected = selected;
            rec.selected_index = selected;
            bar->Invalidate();
        }
    });
}

void rsf_haiku_set_selected_index(uint64_t node, int32_t index)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_TABBAR)
            return;
        RsfTabBarView* bar = static_cast<RsfTabBarView*>(rec.view);
        int32_t selected = index;
        if (!bar->fTabs.empty())
            selected = std::clamp(selected, 0, (int32_t)bar->fTabs.size() - 1);
        else
            selected = 0;
        rec.selected_index = selected;
        bar->fSelected = selected;
        bar->Invalidate();
    });
}

void rsf_haiku_set_selection(uint64_t node, const int32_t* rows, int32_t count)
{
    std::vector<int32_t> selection;
    if (rows != nullptr && count > 0) {
        if (count > std::numeric_limits<int32_t>::max() / 4)
            return;
        selection.assign(rows, rows + count);
    }
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.selection = selection;
        if (rec.kind == RSF_WK_TABLE) {
            static_cast<RsfTableView*>(rec.view)->SetSelection(selection);
        } else if (rec.kind == RSF_WK_TREE) {
            static_cast<RsfTreeView*>(rec.view)->SetSelection(selection);
        } else if (rec.kind == RSF_WK_LISTBOX) {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                RsfListView* list = dynamic_cast<RsfListView*>(
                    box->fScroll->Target());
                if (list != nullptr)
                    list->SetSelectionRows(selection.empty() ? nullptr
                        : selection.data(), (int32_t)selection.size());
            }
        }
    });
}

static std::vector<std::vector<std::string>> parse_grid_rows(const char* text,
    int32_t textLen, const int32_t* cells, int32_t cellCount,
    const int32_t* rowLens, int32_t rowCount)
{
    std::vector<std::vector<std::string>> rows;
    if (rowCount <= 0 || rowLens == nullptr || textLen < 0)
        return rows;
    if (rowCount > 1000000)
        rowCount = 1000000;
    rows.reserve((size_t)rowCount);
    int64_t at = 0;
    for (int32_t r = 0; r < rowCount; ++r) {
        int64_t n = std::max<int64_t>(0, rowLens[r]);
        if (n > 1000000)
            n = 1000000;
        std::vector<std::string> row;
        row.reserve((size_t)n);
        for (int64_t c = 0; c < n; ++c, ++at) {
            if (cells == nullptr || at < 0 || at >= (int64_t)cellCount
                || (text == nullptr && textLen > 0)) {
                row.emplace_back();
                continue;
            }
            if (at > std::numeric_limits<int64_t>::max() / 2 - 1) {
                row.emplace_back();
                continue;
            }
            int64_t off = cells[at * 2];
            int64_t len = cells[at * 2 + 1];
            if (off < 0 || len < 0 || off > (int64_t)textLen
                || len > (int64_t)textLen - off
                || (len > 0 && text == nullptr)) {
                row.emplace_back();
            } else {
                row.emplace_back(text + off, (size_t)len);
            }
        }
        rows.push_back(std::move(row));
    }
    return rows;
}

static std::vector<RsfGridColumn> parse_grid_columns(
    const std::vector<std::vector<std::string>>& rows, bool isRows)
{
    std::vector<RsfGridColumn> cols;
    for (const auto& row : rows) {
        RsfGridColumn col;
        if (!row.empty())
            col.title = row[0];
        if (isRows) {
            char* endp = nullptr;
            if (row.size() > 1) {
                long w = std::strtol(grid_trim(row[1]).c_str(), &endp, 10);
                if (endp != nullptr && *endp == '\0' && w > 0)
                    col.weight = (int32_t)std::min<long>(w, 100000);
            }
            if (row.size() > 2) {
                long width = std::strtol(grid_trim(row[2]).c_str(), &endp, 10);
                if (endp != nullptr && *endp == '\0' && width > 0)
                    col.width = (int32_t)std::min<long>(width, 100000);
            }
            if (row.size() > 3)
                col.align = grid_parse_align(row[3]);
        }
        cols.push_back(col);
    }
    return cols;
}

void rsf_haiku_set_columns(uint64_t node, const char* text, int32_t textLen,
    const int32_t* cells, int32_t cellCount, const int32_t* rowLens,
    int32_t rowCount, int32_t isRows)
{
    auto raw = parse_grid_rows(text, textLen, cells, cellCount, rowLens,
        rowCount);
    std::vector<RsfGridColumn> cols = parse_grid_columns(raw, isRows != 0);
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_TABLE)
            static_cast<RsfTableView*>(rec.view)->SetColumns(cols);
        else if (rec.kind == RSF_WK_TREE)
            static_cast<RsfTreeView*>(rec.view)->SetColumns(cols);
    });
}

void rsf_haiku_set_rows(uint64_t node, const char* text, int32_t textLen,
    const int32_t* cells, int32_t cellCount, const int32_t* rowLens,
    int32_t rowCount)
{
    auto rows = parse_grid_rows(text, textLen, cells, cellCount, rowLens,
        rowCount);
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_TABLE)
            static_cast<RsfTableView*>(rec.view)->SetRows(rows);
        else if (rec.kind == RSF_WK_TREE)
            static_cast<RsfTreeView*>(rec.view)->SetRows(rows);
    });
}

void rsf_haiku_set_table_flags(uint64_t node, int32_t header,
    int32_t showGrid, int32_t wordWrap, int32_t noSelection,
    int32_t scrollbar, int32_t rowHeight)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_TABLE) {
            static_cast<RsfTableView*>(rec.view)->SetFlags(header != 0,
                showGrid != 0, wordWrap != 0, noSelection != 0,
                scrollbar != 0, rowHeight);
        } else if (rec.kind == RSF_WK_TREE) {
            static_cast<RsfTreeView*>(rec.view)->SetFlags(header != 0,
                showGrid != 0, wordWrap != 0, noSelection != 0,
                scrollbar != 0, rowHeight);
        }
    });
}

void rsf_haiku_set_cell(uint64_t table, uint64_t child, int32_t row,
    int32_t column)
{
    RsfWindow* window = nullptr;
    bool bothPresent = false;
    {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        auto tit = g_widgets.find(table);
        auto cit = g_widgets.find(child);
        bothPresent = tit != g_widgets.end() && cit != g_widgets.end();
        if (bothPresent)
            window = tit->second.window;
    }
    if (bothPresent && window != nullptr) {
        with_window(window, [&](RsfWindow* w) {
            (void)w;
            std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
            auto tit = g_widgets.find(table);
            auto cit = g_widgets.find(child);
            if (tit == g_widgets.end() || cit == g_widgets.end())
                return;
            g_pending_cells.erase(child);
            attach_cell_widget(table, child, row, column);
        });
        return;
    }
    std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
    PendingCellInfo info;
    info.table = table;
    info.row = row;
    info.column = column;
    g_pending_cells[child] = info;
}

void rsf_haiku_register_icon(const char* name, const uint8_t* data,
    int32_t len)
{
    if (name == nullptr || name[0] == '\0')
        return;
    std::string key(name);
    BBitmap* decoded = decode_png(data, len);
    BBitmap* scaled = decoded != nullptr ? scale_bitmap(decoded, 16) : nullptr;
    delete decoded;
    if (scaled == nullptr)
        return;
    std::lock_guard<std::mutex> lock(g_grid_icons_mutex);
    auto old = g_grid_icons.find(key);
    if (old != g_grid_icons.end()) {
        if (old->second != nullptr)
            g_retired_grid_icons.push_back(old->second);
        old->second = scaled;
    } else {
        g_grid_icons[key] = scaled;
    }
}

int32_t rsf_haiku_get_selection(uint64_t node, int32_t* out, int32_t cap)
{
    std::vector<int32_t> rows;
    bool ok = with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind == RSF_WK_TABLE) {
            static_cast<RsfTableView*>(rec.view)->GetSelection(rows);
        } else if (rec.kind == RSF_WK_TREE) {
            static_cast<RsfTreeView*>(rec.view)->GetSelection(rows);
        } else if (rec.kind == RSF_WK_LISTBOX) {
            RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
            if (box->fScroll != nullptr) {
                RsfListView* list = dynamic_cast<RsfListView*>(
                    box->fScroll->Target());
                if (list != nullptr) {
                    int32_t row = list->SelectedRow();
                    if (row >= 0)
                        rows.push_back(row);
                }
            }
        }
    });
    if (!ok)
        return 0;
    int32_t count = (int32_t)rows.size();
    if (out != nullptr && cap > 0) {
        int32_t copy = std::min<int32_t>(count, cap);
        for (int32_t i = 0; i < copy; ++i)
            out[i] = rows[i];
    }
    return count;
}

void rsf_haiku_set_int_range(uint64_t node, int32_t min, int32_t max)
{
    int32_t lo = std::min(min, max);
    int32_t hi = std::max(min, max);
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.min_i = lo;
        rec.max_i = hi;
        switch (rec.kind) {
            case RSF_WK_SLIDER: {
                RsfSlider* slider = static_cast<RsfSlider*>(rec.view);
                int32_t value = std::clamp(rec.value_i, lo, hi);
                slider->SetLimits(lo, hi);
                slider->SetValueQuiet(value);
                rec.value_i = value;
                break;
            }
            case RSF_WK_SPINBOX:
                static_cast<RsfSpinBoxView*>(rec.view)->SetIntRange(lo, hi);
                break;
            case RSF_WK_SCROLLBAR: {
                RsfScrollBarView* bar = static_cast<RsfScrollBarView*>(rec.view);
                bar->fMin = lo;
                bar->fMax = hi;
                bar->fValue = std::clamp(bar->fValue, lo, hi);
                bar->Invalidate();
                break;
            }
            case RSF_WK_PROGRESSBAR: {
                RsfProgressView* bar = static_cast<RsfProgressView*>(rec.view);
                bar->fMin = lo;
                bar->fMax = hi;
                bar->Invalidate();
                break;
            }
            default:
                break;
        }
    });
}

void rsf_haiku_set_int_value(uint64_t node, int32_t value)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.value_i = value;
        switch (rec.kind) {
            case RSF_WK_SLIDER:
                static_cast<RsfSlider*>(rec.view)->SetValueQuiet(value);
                break;
            case RSF_WK_SPINBOX:
                static_cast<RsfSpinBoxView*>(rec.view)->SetIntValue(value);
                break;
            case RSF_WK_SCROLLBAR: {
                RsfScrollBarView* bar = static_cast<RsfScrollBarView*>(rec.view);
                bar->fValue = std::clamp(value, std::min(bar->fMin, bar->fMax),
                    std::max(bar->fMin, bar->fMax));
                bar->Invalidate();
                break;
            }
            case RSF_WK_PROGRESSBAR: {
                RsfProgressView* bar = static_cast<RsfProgressView*>(rec.view);
                bar->fValue = std::clamp(value, std::min(bar->fMin, bar->fMax),
                    std::max(bar->fMin, bar->fMax));
                bar->Invalidate();
                break;
            }
            default:
                break;
        }
    });
}

void rsf_haiku_set_float_range(uint64_t node, double min, double max)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.min_f = min;
        rec.max_f = std::max(min, max);
        if (rec.kind == RSF_WK_DOUBLESPINBOX) {
            static_cast<RsfSpinBoxView*>(rec.view)->SetFloatRange(rec.min_f,
                rec.max_f);
        }
    });
}

void rsf_haiku_set_float_value(uint64_t node, double value)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.value_f = value;
        if (rec.kind == RSF_WK_DOUBLESPINBOX)
            static_cast<RsfSpinBoxView*>(rec.view)->SetFloatValue(value);
    });
}

void rsf_haiku_set_decimals(uint64_t node, int32_t decimals)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.decimals = std::clamp(decimals, 0, 20);
        if (rec.kind == RSF_WK_DOUBLESPINBOX)
            static_cast<RsfSpinBoxView*>(rec.view)->SetDecimals(rec.decimals);
    });
}

void rsf_haiku_set_orientation(uint64_t node, int32_t horizontal)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.horizontal = horizontal != 0;
        if (rec.kind == RSF_WK_SCROLLBAR) {
            RsfScrollBarView* bar = static_cast<RsfScrollBarView*>(rec.view);
            bar->fHorizontal = horizontal != 0;
            bar->Invalidate();
        } else if (rec.kind == RSF_WK_SPLITTER) {
            RsfSplitterView* splitter = static_cast<RsfSplitterView*>(rec.view);
            splitter->fHorizontal = horizontal != 0;
            splitter->Invalidate();
        }
    });
}

void rsf_haiku_set_page_step(uint64_t node, int32_t step)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.page_step = std::max(1, step);
        if (rec.kind == RSF_WK_SCROLLBAR) {
            RsfScrollBarView* bar = static_cast<RsfScrollBarView*>(rec.view);
            bar->fPageStep = rec.page_step;
            bar->Invalidate();
        }
    });
}

void rsf_haiku_set_text_visible(uint64_t node, int32_t visible)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.text_visible = visible != 0;
        if (rec.kind == RSF_WK_PROGRESSBAR) {
            RsfProgressView* bar = static_cast<RsfProgressView*>(rec.view);
            bar->fTextVisible = rec.text_visible;
            bar->Invalidate();
        }
    });
}

void rsf_haiku_set_progress(uint64_t node, int32_t value)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        rec.value_i = value;
        if (rec.kind == RSF_WK_PROGRESSBAR) {
            RsfProgressView* bar = static_cast<RsfProgressView*>(rec.view);
            bar->fValue = std::clamp(value, std::min(bar->fMin, bar->fMax),
                std::max(bar->fMin, bar->fMax));
            bar->Invalidate();
        }
    });
}

void rsf_haiku_set_rich_html(uint64_t node, const char* text,
    int32_t textLen, const RsfHaikuRichRun* runs, int32_t runCount,
    const char* hrefBuf, int32_t hrefLen)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_RICHTEXTAREA)
            return;
        RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
        if (box->fScroll == nullptr)
            return;
        RsfRichTextView* view = dynamic_cast<RsfRichTextView*>(
            box->fScroll->Target());
        if (view != nullptr)
            view->setRichHtml(text, textLen, runs, runCount, hrefBuf, hrefLen);
    });
}

int32_t rsf_haiku_get_text(uint64_t node, char* out, int32_t cap)
{
    int32_t length = 0;
    bool ok = with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        std::string value = widget_text_value(rec);
        length = (int32_t)value.size();
        if (out != nullptr && cap > 0) {
            int32_t copy = std::min<int32_t>(length, cap - 1);
            std::memcpy(out, value.data(), (size_t)copy);
            out[copy] = '\0';
        }
    });
    return ok ? length : 0;
}

int32_t rsf_haiku_get_rich_html(uint64_t node, char* out, int32_t cap)
{
    int32_t length = 0;
    bool ok = with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_RICHTEXTAREA)
            return;
        RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
        if (box->fScroll == nullptr)
            return;
        RsfRichTextView* view = dynamic_cast<RsfRichTextView*>(
            box->fScroll->Target());
        if (view == nullptr)
            return;
        std::string html = view->serializeHtml();
        length = (int32_t)html.size();
        if (out != nullptr && cap > 0) {
            int32_t copy = std::min<int32_t>(length, cap - 1);
            std::memcpy(out, html.data(), (size_t)copy);
            out[copy] = '\0';
        }
    });
    return ok ? length : 0;
}

int32_t rsf_haiku_list_selected(uint64_t node, int32_t* out, int32_t cap)
{
    int32_t count = 0;
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_LISTBOX)
            return;
        RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
        if (box->fScroll == nullptr)
            return;
        RsfListView* list = dynamic_cast<RsfListView*>(
            box->fScroll->Target());
        if (list == nullptr)
            return;
        int32_t row = list->SelectedRow();
        if (row >= 0) {
            count = 1;
            if (out != nullptr && cap > 0)
                out[0] = row;
        }
    });
    return count;
}

void rsf_haiku_focus_widget(uint64_t node)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        switch (rec.kind) {
            case RSF_WK_TEXTFIELD:
            case RSF_WK_DATEPICKER:
            case RSF_WK_TIMEPICKER:
                static_cast<RsfTextFieldView*>(rec.view)->MakeFocus(true);
                break;
            case RSF_WK_TEXTAREA:
            case RSF_WK_RICHTEXTAREA:
            case RSF_WK_LISTBOX: {
                RsfScrollBox* box = static_cast<RsfScrollBox*>(rec.view);
                if (box->fScroll != nullptr && box->fScroll->Target() != nullptr)
                    box->fScroll->Target()->MakeFocus(true);
                break;
            }
            case RSF_WK_SPINBOX:
            case RSF_WK_DOUBLESPINBOX: {
                RsfSpinBoxView* spin = static_cast<RsfSpinBoxView*>(rec.view);
                if (spin->fText != nullptr)
                    spin->fText->MakeFocus(true);
                break;
            }
            default:
                rec.view->MakeFocus(true);
                break;
        }
    });
}

void rsf_haiku_splitter_set_layout(uint64_t node, int32_t horizontal,
    const int32_t* dividers, int32_t count)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_SPLITTER)
            return;
        static_cast<RsfSplitterView*>(rec.view)->SetLayout(horizontal != 0,
            dividers, count);
    });
}

void rsf_haiku_set_canvas(uint64_t node, int32_t width, int32_t height,
    const RsfHaikuDrawOp* ops, int32_t opCount, const char* textBuf,
    int32_t textLen, const uint8_t* dataBuf, int32_t dataLen)
{
    with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.kind != RSF_WK_SELFDRAWN)
            return;
        static_cast<RsfCanvasView*>(rec.view)->setCanvas(width, height, ops,
            opCount, textBuf, textLen, dataBuf, dataLen);
    });
}

int32_t rsf_haiku_native_hint(uint64_t node, int32_t what, int32_t* outWidth,
    int32_t* outHeight)
{
    if (outWidth != nullptr)
        *outWidth = 0;
    if (outHeight != nullptr)
        *outHeight = 0;
    int32_t w = 0;
    int32_t h = 0;
    int32_t kind = 0;
    bool ok = with_widget(node, [&](WidgetRec& rec, RsfWindow* window) {
        (void)window;
        if (rec.view == nullptr)
            return;
        kind = rec.kind;
        float pw = 0.0f;
        float ph = 0.0f;
        rec.view->GetPreferredSize(&pw, &ph);
        w = (int32_t)std::ceil(std::max(0.0f, pw));
        h = (int32_t)std::ceil(std::max(0.0f, ph));
    });
    if (!ok)
        return 0;
    if (what == 1) {
        switch (kind) {
            case RSF_WK_BUTTON:
            case RSF_WK_CHECKBOX:
            case RSF_WK_RADIOBUTTON:
            case RSF_WK_TEXTFIELD:
            case RSF_WK_COMBOBOX:
            case RSF_WK_SPINBOX:
            case RSF_WK_DOUBLESPINBOX:
            case RSF_WK_DATEPICKER:
            case RSF_WK_TIMEPICKER:
                w = std::min(w, 48);
                break;
            case RSF_WK_TEXTAREA:
            case RSF_WK_RICHTEXTAREA:
            case RSF_WK_LISTBOX:
                w = std::min(w, 120);
                h = std::min(h, 60);
                break;
            case RSF_WK_TABLE:
            case RSF_WK_TREE:
                w = 80;
                h = 60;
                break;
            case RSF_WK_TEXT:
            case RSF_WK_HYPERLINK:
                w = std::min(w, 40);
                break;
            default:
                break;
        }
    }
    if (outWidth != nullptr)
        *outWidth = w;
    if (outHeight != nullptr)
        *outHeight = h;
    return 1;
}

void rsf_haiku_theme_color(int32_t role, int32_t* r, int32_t* g, int32_t* b)
{
    color_which which = B_PANEL_BACKGROUND_COLOR;
    switch (role) {
        case 0: which = B_PANEL_BACKGROUND_COLOR; break;
        case 1: which = B_PANEL_TEXT_COLOR; break;
        case 2: which = B_DOCUMENT_BACKGROUND_COLOR; break;
        case 3: which = B_CONTROL_BORDER_COLOR; break;
        case 4: which = B_CONTROL_HIGHLIGHT_COLOR; break;
        case 5: which = B_CONTROL_HIGHLIGHT_COLOR; break;
        case 6: which = B_LINK_TEXT_COLOR; break;
        case 7: which = B_FAILURE_COLOR; break;
        case 8: which = B_SUCCESS_COLOR; break;
        default: return;
    }
    rgb_color color = ui_color(which);
    if (r != nullptr)
        *r = color.red;
    if (g != nullptr)
        *g = color.green;
    if (b != nullptr)
        *b = color.blue;
}

int32_t rsf_haiku_theme_font(int32_t fixed, char* family, int32_t cap,
    int32_t* size, int32_t* bold, int32_t* italic, int32_t* underline)
{
    const BFont* font = fixed ? be_fixed_font : be_plain_font;
    if (font == nullptr)
        return 0;
    font_family fam;
    font_style style;
    font->GetFamilyAndStyle(&fam, &style);
    if (family != nullptr && cap > 0) {
        std::strncpy(family, fam, (size_t)cap - 1);
        family[cap - 1] = '\0';
    }
    if (size != nullptr)
        *size = (int32_t)std::lround(font->Size());
    uint16_t face = font->Face();
    if (bold != nullptr)
        *bold = (face & B_BOLD_FACE) ? 1 : 0;
    if (italic != nullptr)
        *italic = (face & B_ITALIC_FACE) ? 1 : 0;
    if (underline != nullptr)
        *underline = (face & B_UNDERSCORE_FACE) ? 1 : 0;
    return 1;
}

void rsf_haiku_button_pref_size(const char* text, const uint8_t* iconData,
    int32_t iconLen, int32_t iconSize, int32_t flat, int32_t* outWidth,
    int32_t* outHeight)
{
    BButton* button = new BButton("rsfusion-probe", text != nullptr ? text : "",
        nullptr, B_WILL_DRAW);
    if (flat != 0)
        button->SetFlat(true);
    BBitmap* icon = nullptr;
    if (iconData != nullptr && iconLen > 0) {
        BBitmap* decoded = decode_png(iconData, iconLen);
        icon = decoded != nullptr ? scale_bitmap(decoded,
            iconSize > 0 ? iconSize : 16) : nullptr;
        delete decoded;
        if (icon != nullptr)
            button->SetIcon(icon);
    }
    float w = 0.0f;
    float h = 0.0f;
    button->GetPreferredSize(&w, &h);
    delete button;
    delete icon;
    if (outWidth != nullptr)
        *outWidth = (int32_t)std::ceil(std::max(0.0f, w));
    if (outHeight != nullptr)
        *outHeight = (int32_t)std::ceil(std::max(0.0f, h));
}

void rsf_haiku_measure_text(const char* family, int32_t size, int32_t bold,
    int32_t italic, int32_t underline, const char* text, int32_t* outWidth,
    int32_t* outHeight)
{
    BFont font = pick_font(family, size, bold, italic, underline);
    const char* value = text != nullptr ? text : "";
    float width = font.StringWidth(value);
    font_height height{};
    font.GetHeight(&height);
    if (outWidth != nullptr)
        *outWidth = (int32_t)std::ceil(std::max(0.0f, width));
    if (outHeight != nullptr)
        *outHeight = (int32_t)std::ceil(std::max(0.0f,
            height.ascent + height.descent + height.leading));
}

int32_t rsf_haiku_font_metrics(const char* family, int32_t size, int32_t bold,
    int32_t italic, int32_t underline, int32_t* outHeight, int32_t* outAscent,
    int32_t* outDescent)
{
    BFont font = pick_font(family, size, bold, italic, underline);
    font_height height{};
    font.GetHeight(&height);
    int32_t total = (int32_t)std::ceil(std::max(0.0f,
        height.ascent + height.descent + height.leading));
    int32_t ascent = (int32_t)std::lround(std::max(0.0f, height.ascent));
    if (total <= 0)
        return 0;
    ascent = std::clamp(ascent, 1, total);
    if (outHeight != nullptr)
        *outHeight = total;
    if (outAscent != nullptr)
        *outAscent = ascent;
    if (outDescent != nullptr)
        *outDescent = std::max(0, total - ascent);
    return 1;
}

static std::vector<RsfShortcutSpec> parse_shortcut_buffer(
    const int32_t* entries, int32_t count, const char* actions,
    int32_t actionsLen, uint64_t target)
{
    std::vector<RsfShortcutSpec> out;
    if (entries == nullptr || count <= 0 || actionsLen < 0
        || count > std::numeric_limits<int32_t>::max() / 5)
        return out;
    if (actions == nullptr && actionsLen > 0)
        return out;
    out.reserve((size_t)count);
    for (int32_t i = 0; i < count; ++i) {
        const int32_t* e = entries + (int64_t)i * 5;
        RsfShortcutSpec spec;
        spec.key = e[0];
        spec.codepoint = e[1];
        spec.mods = (uint32_t)e[2];
        spec.target = target;
        int64_t off = e[3];
        int64_t len = e[4];
        if (actions != nullptr && len > 0 && off >= 0
            && off <= (int64_t)actionsLen
            && len <= (int64_t)actionsLen - off) {
            spec.action.assign(actions + off, (size_t)len);
        }
        out.push_back(spec);
    }
    return out;
}

void rsf_haiku_set_widget_shortcuts(uint64_t node, const int32_t* entries,
    int32_t count, const char* actions, int32_t actionsLen)
{
    if (count <= 0 || entries == nullptr) {
        std::lock_guard<std::mutex> lock(g_shortcut_mutex);
        g_widget_shortcuts.erase(node);
        return;
    }
    std::vector<RsfShortcutSpec> parsed = parse_shortcut_buffer(entries,
        count, actions, actionsLen, node);
    std::lock_guard<std::mutex> lock(g_shortcut_mutex);
    g_widget_shortcuts[node] = std::move(parsed);
}

void rsf_haiku_set_window_shortcuts(uint64_t window, uint64_t rootNode,
    const int32_t* entries, int32_t count, const char* actions,
    int32_t actionsLen)
{
    std::vector<RsfShortcutSpec> added;
    if (count > 0 && entries != nullptr)
        added = parse_shortcut_buffer(entries, count, actions, actionsLen,
            rootNode);
    std::lock_guard<std::mutex> lock(g_shortcut_mutex);
    auto it = g_window_shortcuts.find(window);
    if (it != g_window_shortcuts.end()) {
        std::vector<RsfShortcutSpec>& list = it->second;
        list.erase(std::remove_if(list.begin(), list.end(),
            [&](const RsfShortcutSpec& spec) {
                return spec.target == rootNode;
            }),
            list.end());
        list.insert(list.end(), added.begin(), added.end());
        if (list.empty())
            g_window_shortcuts.erase(it);
    } else if (!added.empty()) {
        g_window_shortcuts[window] = std::move(added);
    }
}

uint64_t rsf_haiku_menubar_begin(uint64_t window)
{
    (void)window;
    BMenuBar* bar = new BMenuBar(BRect(0, 0, 10, 10), "rsfusion-menubar");
    return reinterpret_cast<uint64_t>(bar);
}

uint64_t rsf_haiku_menu_create(uint64_t window, uint64_t root,
    const char* label)
{
    (void)window;
    (void)root;
    BMenu* menu = new BMenu(label != nullptr ? label : "");
    return reinterpret_cast<uint64_t>(menu);
}

void rsf_haiku_menubar_add_menu(uint64_t barHandle, uint64_t menuHandle)
{
    BMenuBar* bar = reinterpret_cast<BMenuBar*>(barHandle);
    BMenu* menu = reinterpret_cast<BMenu*>(menuHandle);
    if (bar == nullptr || menu == nullptr)
        return;
    bar->AddItem(menu);
}

void rsf_haiku_menu_add_item(uint64_t menuHandle, uint64_t window,
    uint64_t root, const char* label, const char* action, int32_t checked,
    const char* shortcut, const char* tooltip, const uint8_t* iconData,
    int32_t iconLen)
{
    (void)tooltip;
    BMenu* menu = reinterpret_cast<BMenu*>(menuHandle);
    if (menu == nullptr)
        return;
    std::string act = action != nullptr ? action : "";
    BBitmap* icon = nullptr;
    if (iconData != nullptr && iconLen > 0) {
        BBitmap* decoded = decode_png(iconData, iconLen);
        icon = decoded != nullptr ? scale_bitmap(decoded, 16) : nullptr;
        delete decoded;
    }
    RsfActionMenuItem* item = new RsfActionMenuItem(
        label != nullptr ? label : "", root, window, act, checked, icon);
    if (shortcut != nullptr && shortcut[0] != '\0') {
        int32_t key = 0, cp = 0;
        uint32_t mods = 0;
        char displayChar = 0;
        uint32_t displayMods = 0;
        if (rsf_parse_shortcut_text(shortcut, key, cp, mods, displayChar,
                displayMods)) {
            if (!act.empty())
                rsf_chrome_add_accel(window, key, cp, mods, root, act);
            if (displayChar != 0)
                item->SetShortcut(displayChar, displayMods);
        }
    }
    menu->AddItem(item);
}

void rsf_haiku_menu_add_separator(uint64_t menuHandle)
{
    BMenu* menu = reinterpret_cast<BMenu*>(menuHandle);
    if (menu != nullptr)
        menu->AddSeparatorItem();
}

void rsf_haiku_menu_add_submenu(uint64_t parentHandle, uint64_t submenuHandle)
{
    BMenu* parent = reinterpret_cast<BMenu*>(parentHandle);
    BMenu* submenu = reinterpret_cast<BMenu*>(submenuHandle);
    if (parent == nullptr || submenu == nullptr)
        return;
    parent->AddItem(submenu);
}

void rsf_haiku_menubar_end(uint64_t windowHandle, uint64_t barHandle)
{
    BMenuBar* bar = reinterpret_cast<BMenuBar*>(barHandle);
    auto it = g_windows.find(windowHandle);
    if (it == g_windows.end()) {
        delete bar;
        return;
    }
    bool installed = false;
    bool ok = with_window(it->second, [&](RsfWindow* window) {
        window->InstallMenuBar(bar);
        installed = true;
    });
    if (!ok && !installed)
        delete bar;
}

uint64_t rsf_haiku_toolbar_begin(uint64_t windowHandle, uint64_t root,
    const char* label, const char* position, int32_t hidden,
    const uint8_t* iconData, int32_t iconLen)
{
    (void)iconData;
    (void)iconLen;
    auto it = g_windows.find(windowHandle);
    if (it == g_windows.end())
        return 0;
    std::string pos = position != nullptr ? position : "top";
    bool vertical = pos == "left" || pos == "right";
    RsfToolBarView* toolbar = nullptr;
    with_window(it->second, [&](RsfWindow* window) {
        toolbar = new RsfToolBarView(windowHandle, root, label, pos.c_str(),
            hidden != 0, vertical);
        window->AttachToolbar(toolbar);
    });
    return reinterpret_cast<uint64_t>(toolbar);
}

void rsf_haiku_toolbar_add_item(uint64_t toolbarHandle, uint64_t windowHandle,
    uint64_t root, const char* label, const char* action, int32_t checked,
    const char* shortcut, const char* tooltip, const uint8_t* iconData,
    int32_t iconLen)
{
    auto tit = g_windows.find(windowHandle);
    RsfToolBarView* toolbar = reinterpret_cast<RsfToolBarView*>(toolbarHandle);
    if (tit == g_windows.end() || toolbar == nullptr)
        return;
    std::string act = action != nullptr ? action : "";
    std::string labelStr = label != nullptr ? label : "";
    std::string tip = tooltip != nullptr ? tooltip : "";
    std::string shortcutStr = shortcut != nullptr ? shortcut : "";
    if (!shortcutStr.empty()) {
        if (!tip.empty())
            tip += " (" + shortcutStr + ")";
        else
            tip = shortcutStr;
    }
    with_window(tit->second, [&](RsfWindow* window) {
        (void)window;
        BBitmap* icon = nullptr;
        if (iconData != nullptr && iconLen > 0) {
            BBitmap* decoded = decode_png(iconData, iconLen);
            icon = decoded != nullptr ? scale_bitmap(decoded, 24) : nullptr;
            delete decoded;
        }
        RsfToolButton* button = new RsfToolButton(root, windowHandle, act,
            checked >= 0, checked == 1, labelStr.c_str());
        if (icon != nullptr)
            button->SetOwnedIcon(icon);
        toolbar->AddItemView(button, false);
        if (!tip.empty())
            button->SetToolTip(tip.c_str());
        if (!shortcutStr.empty() && !act.empty()) {
            int32_t key = 0, cp = 0;
            uint32_t mods = 0;
            char displayChar = 0;
            uint32_t displayMods = 0;
            if (rsf_parse_shortcut_text(shortcutStr.c_str(), key, cp, mods,
                    displayChar, displayMods)) {
                rsf_chrome_add_accel(windowHandle, key, cp, mods, root, act);
            }
        }
    });
}

void rsf_haiku_toolbar_add_separator(uint64_t toolbarHandle)
{
    RsfToolBarView* toolbar = reinterpret_cast<RsfToolBarView*>(toolbarHandle);
    if (toolbar == nullptr)
        return;
    auto wit = g_windows.find(toolbar->fWindow);
    if (wit == g_windows.end())
        return;
    with_window(wit->second, [&](RsfWindow* window) {
        (void)window;
        toolbar->AddItemView(new RsfToolBarSeparator(toolbar->fVertical), true);
    });
}

void rsf_haiku_toolbar_end(uint64_t toolbarHandle)
{
    RsfToolBarView* toolbar = reinterpret_cast<RsfToolBarView*>(toolbarHandle);
    if (toolbar == nullptr)
        return;
    auto wit = g_windows.find(toolbar->fWindow);
    if (wit == g_windows.end())
        return;
    with_window(wit->second, [&](RsfWindow* window) {
        toolbar->SetHiddenState(toolbar->fHidden);
        toolbar->LayoutItems();
        window->RelayoutChrome();
        window->ResizeForContent(window->fDesiredContentW,
            window->fDesiredContentH);
        if (window->fContent != nullptr)
            window->fContent->Invalidate();
    });
}

uint64_t rsf_haiku_tray_begin(uint64_t windowHandle, uint64_t root,
    const uint8_t* iconData, int32_t iconLen, const char* tooltip)
{
    BBitmap* icon = nullptr;
    bool iconFromWindow = false;
    if (iconData != nullptr && iconLen > 0) {
        BBitmap* decoded = decode_png(iconData, iconLen);
        icon = decoded != nullptr ? scale_bitmap(decoded, 24) : nullptr;
        delete decoded;
    }
    if (icon == nullptr) {
        // No explicit tray pixmap (or decoding failed): follow the window icon,
        // including later set_window_icon() updates.
        iconFromWindow = true;
        if (g_window_icon_bitmap != nullptr)
            icon = scale_bitmap(g_window_icon_bitmap, 24);
    }
    if (g_tray_window != nullptr) {
        destroy_window_pointer(g_tray_window);
        g_tray_window = nullptr;
    }
    RsfTrayWindow* tray = new RsfTrayWindow(root, windowHandle, icon,
        iconFromWindow, tooltip);
    g_tray_window = tray;
    return reinterpret_cast<uint64_t>(tray);
}

void rsf_haiku_tray_add_item(uint64_t trayHandle, uint64_t windowHandle,
    uint64_t root, const char* label, const char* action, int32_t checked,
    const char* shortcut, const uint8_t* iconData, int32_t iconLen)
{
    RsfTrayWindow* tray = reinterpret_cast<RsfTrayWindow*>(trayHandle);
    if (tray == nullptr)
        return;
    RsfTrayView::TrayItem item;
    item.label = label != nullptr ? label : "";
    item.action = action != nullptr ? action : "";
    item.checked = checked;
    item.shortcut = shortcut != nullptr ? shortcut : "";
    if (tray->LockWithTimeout(3000000) != B_OK)
        return;
    if (iconData != nullptr && iconLen > 0) {
        BBitmap* decoded = decode_png(iconData, iconLen);
        item.icon = decoded != nullptr ? scale_bitmap(decoded, 16) : nullptr;
        delete decoded;
    }
    if (!item.shortcut.empty() && !item.action.empty()) {
        int32_t key = 0, cp = 0;
        uint32_t mods = 0;
        char displayChar = 0;
        uint32_t displayMods = 0;
        if (rsf_parse_shortcut_text(item.shortcut.c_str(), key, cp, mods,
                displayChar, displayMods)) {
            rsf_chrome_add_accel(windowHandle, key, cp, mods, root,
                item.action);
        }
    }
    tray->fView->fItems.push_back(item);
    tray->Unlock();
}

void rsf_haiku_tray_add_separator(uint64_t trayHandle)
{
    RsfTrayWindow* tray = reinterpret_cast<RsfTrayWindow*>(trayHandle);
    if (tray == nullptr)
        return;
    RsfTrayView::TrayItem item;
    item.separator = true;
    if (tray->LockWithTimeout(3000000) == B_OK) {
        tray->fView->fItems.push_back(item);
        tray->Unlock();
    }
}

void rsf_haiku_tray_end(uint64_t trayHandle, int32_t visible)
{
    RsfTrayWindow* tray = reinterpret_cast<RsfTrayWindow*>(trayHandle);
    if (tray == nullptr)
        return;
    if (tray->LockWithTimeout(3000000) != B_OK)
        return;
    if (visible != 0) {
        tray->Show();
        tray->fShown = true;
    } else if (tray->fShown) {
        tray->Hide();
    }
    tray->Unlock();
}

void rsf_haiku_set_window_icon(uint64_t windowHandle, const uint8_t* data,
    int32_t len)
{
    (void)windowHandle;
    BBitmap* decoded = decode_png(data, len);
    delete g_window_icon_bitmap;
    g_window_icon_bitmap = decoded;
    if (g_tray_window != nullptr) {
        BBitmap* fallback = g_window_icon_bitmap != nullptr
            ? scale_bitmap(g_window_icon_bitmap, 24) : nullptr;
        if (g_tray_window->LockWithTimeout(3000000) == B_OK) {
            g_tray_window->fView->SetWindowFallbackIcon(fallback);
            g_tray_window->Unlock();
        } else {
            delete fallback;
        }
    }
}

void rsf_haiku_bind_dialog_parent(uint64_t childHandle, uint64_t parentHandle)
{
    auto childIt = g_windows.find(childHandle);
    if (childIt == g_windows.end())
        return;
    RsfWindow* child = childIt->second;
    auto parentIt = g_windows.find(parentHandle);
    RsfWindow* parent = nullptr;
    if (parentIt != g_windows.end() && parentIt->second != child)
        parent = parentIt->second;
    child->fModalParent = parent;
    rsf_bind_modal_window(child, parent);
    rsf_center_modal_window(child, parent, true);
}

int32_t rsf_haiku_clipboard_set_text(const char* text)
{
    if (be_clipboard->IsLocked() || !be_clipboard->Lock())
        return 0;
    be_clipboard->Clear();
    BMessage* data = be_clipboard->Data();
    int32_t result = 0;
    if (data != nullptr) {
        data->AddString("text/plain", text != nullptr ? text : "");
        result = be_clipboard->Commit() == B_OK ? 1 : 0;
    }
    be_clipboard->Unlock();
    return result;
}

int32_t rsf_haiku_clipboard_get_text(char* out, int32_t cap)
{
    if (be_clipboard->IsLocked() || !be_clipboard->Lock())
        return -1;
    const char* text = nullptr;
    BMessage* data = be_clipboard->Data();
    if (data == nullptr || data->FindString("text/plain", &text) != B_OK) {
        if (data != nullptr)
            data->FindString("text", &text);
    }
    int32_t result = -1;
    if (text != nullptr) {
        int32_t length = (int32_t)std::strlen(text);
        result = length;
        if (out != nullptr && cap > 0) {
            int32_t copy = std::min(length, cap - 1);
            std::memcpy(out, text, (size_t)copy);
            out[copy] = '\0';
        }
    }
    be_clipboard->Unlock();
    return result;
}

static bool rsf_destroy_file_panel_safe(BFilePanel*& panel)
{
    if (panel == nullptr)
        return true;
    BWindow* window = panel->Window();
    if (window != nullptr) {
        if (window->LockWithTimeout(3000000) != B_OK)
            return false;
        panel->Hide();
        window->Unlock();
    }
    delete panel;
    panel = nullptr;
    return true;
}

static bool rsf_dispose_file_state(RsfFilePanelState* state)
{
    if (state == nullptr)
        return true;
    if (!rsf_destroy_file_panel_safe(state->panel))
        return false;
    delete state->filter;
    state->filter = nullptr;
    delete state;
    return true;
}

void rsf_haiku_shutdown(void)
{
    // 1. Stop any popup tracking helper threads before their menus/windows go.
    {
        std::vector<std::shared_ptr<RsfPopupState>> popups;
        for (auto& kv : g_popups)
            popups.push_back(kv.second);
        g_popups.clear();
        for (auto& state : popups)
            rsf_cancel_and_join_popup(state);
    }
    // 2. Close and join alerts (tracked invokers are released after windows
    //    have exited).
    {
        std::vector<RsfAlertEntry> alerts;
        for (auto& kv : g_alerts)
            alerts.push_back(kv.second);
        g_alerts.clear();
        for (auto& entry : alerts)
            rsf_destroy_alert_entry(entry);
    }
    // 3. Tear down C++-owned dialog/progress/file/tray windows before their
    //    parent RsfWindows.
    for (auto& kv : g_native_dialogs)
        rsf_safe_destroy_window(kv.second, true);
    g_native_dialogs.clear();
    for (auto& kv : g_progress_windows)
        rsf_safe_destroy_window(kv.second, true);
    g_progress_windows.clear();
    for (auto& kv : g_file_tokens) {
        RsfFilePanelState* state = kv.second;
        if (rsf_dispose_file_state(state)) {
            // freed
        }
    }
    g_file_tokens.clear();
    g_file_panels.clear();
    if (g_tray_window != nullptr) {
        destroy_window_pointer(g_tray_window);
        g_tray_window = nullptr;
    }
    // 4. Destroy remaining backend windows deepest-first. A window that fails
    //    to lock is left untouched and leaked safely instead of corrupting it.
    {
        std::vector<std::pair<int, uint64_t>> order;
        for (auto& kv : g_windows) {
            int depth = 0;
            RsfWindow* current = kv.second != nullptr
                ? kv.second->fModalParent : nullptr;
            for (int guard = 0; current != nullptr && guard < 64; ++guard) {
                ++depth;
                if (current->fModalParent == current)
                    break;
                current = current->fModalParent;
            }
            order.push_back({depth, kv.first});
        }
        std::sort(order.begin(), order.end(),
            [](const std::pair<int, uint64_t>& a,
                const std::pair<int, uint64_t>& b) { return a.first > b.first; });
        for (auto& entry : order)
            rsf_haiku_destroy_window(entry.second);
    }
    bool remainingWindows = !g_windows.empty();
    // 5. Clear every global map so a subsequent backend lifetime starts clean.
    {
        std::lock_guard<std::recursive_mutex> wl(g_widgets_mutex);
        g_widgets.clear();
        g_pending_cells.clear();
    }
    g_node_windows.clear();
    g_windows.clear();
    {
        std::lock_guard<std::mutex> sl(g_shortcut_mutex);
        g_widget_shortcuts.clear();
        g_window_shortcuts.clear();
        g_chrome_accels.clear();
        g_view_nodes.clear();
    }
    {
        std::lock_guard<std::mutex> gl(g_grid_icons_mutex);
        for (auto& kv : g_grid_icons) {
            if (!remainingWindows)
                delete kv.second;
        }
        g_grid_icons.clear();
        for (BBitmap* retired : g_retired_grid_icons) {
            if (!remainingWindows)
                delete retired;
        }
        g_retired_grid_icons.clear();
    }
    delete g_window_icon_bitmap;
    g_window_icon_bitmap = nullptr;
    {
        std::lock_guard<std::mutex> ql(g_queue_mutex);
        g_events.clear();
    }
    g_queue_cv.notify_all();
}

uint64_t rsf_haiku_alert_begin(uint64_t parentHandle, const char* title,
    const char* text, int32_t kind, int32_t confirm)
{
    uint64_t token = rsf_next_token();
    alert_type type = B_INFO_ALERT;
    if (kind == 1)
        type = B_WARNING_ALERT;
    else if (kind == 2)
        type = B_STOP_ALERT;
    const char* safeTitle = title != nullptr ? title : "";
    const char* safeText = text != nullptr ? text : "";
    RsfAlert* alert = nullptr;
    if (confirm != 0) {
        alert = new RsfAlert(token, 1, safeTitle, safeText, "Yes", "No",
            nullptr, B_WIDTH_AS_USUAL, B_IDEA_ALERT);
    } else {
        alert = new RsfAlert(token, -1, safeTitle, safeText, "OK", nullptr,
            nullptr, B_WIDTH_AS_USUAL, type);
    }
    if (alert == nullptr)
        return 0;
    RsfWindow* parent = rsf_parent_window(parentHandle);
    alert->fParent = parent;
    rsf_bind_modal_window(alert, parent);
    RsfAlertInvoker* invoker = new RsfAlertInvoker(alert, token);
    RsfAlertEntry entry;
    entry.token = token;
    entry.alert = alert;
    entry.invoker = invoker;
    g_alerts[token] = entry;
    if (alert->Go(invoker) != B_OK) {
        auto it = g_alerts.find(token);
        if (it != g_alerts.end()) {
            RsfAlertEntry failed = it->second;
            g_alerts.erase(it);
            rsf_safe_destroy_window(failed.alert, true);
            delete failed.invoker;
        }
        return 0;
    }
    auto stored = g_alerts.find(token);
    if (stored != g_alerts.end())
        stored->second.thread = alert->Thread();
    return token;
}

uint64_t rsf_haiku_file_begin(uint64_t parentHandle, const char* title,
    const char* filter, int32_t mode)
{
    uint64_t token = rsf_next_token();
    RsfGlobRefFilter* refFilter = nullptr;
    if (mode != 2) {
        std::vector<std::string> patterns;
        bool allFiles = false;
        rsf_parse_file_filter(filter, patterns, allFiles);
        refFilter = new RsfGlobRefFilter(patterns, allFiles);
    }
    BMessenger messenger(be_app_messenger);
    file_panel_mode panelMode = mode == 1 ? B_SAVE_PANEL : B_OPEN_PANEL;
    uint32 flavors = mode == 2
        ? (uint32)B_DIRECTORY_NODE
        : (uint32)(B_FILE_NODE | B_SYMLINK_NODE);
    BMessage panelMessage((uint32)(mode == 1 ? B_SAVE_REQUESTED
        : B_REFS_RECEIVED));
    panelMessage.AddInt64("rsf_token", (int64_t)token);
    BFilePanel* panel = new BFilePanel(panelMode, &messenger, nullptr,
        flavors, false, &panelMessage, refFilter, true, true);
    if (panel == nullptr) {
        delete refFilter;
        return 0;
    }
    panel->SetHideWhenDone(true);
    if (mode == 2)
        panel->SetButtonLabel(B_DEFAULT_BUTTON, "Select");
    BWindow* panelWindow = panel->Window();
    RsfWindow* parent = rsf_parent_window(parentHandle);
    if (panelWindow != nullptr) {
        rsf_bind_modal_window(panelWindow, parent);
        rsf_center_modal_window(panelWindow, parent, false);
        if (panelWindow->LockWithTimeout(1000000) == B_OK) {
            if (title != nullptr)
                panelWindow->SetTitle(title);
            panelWindow->Unlock();
        }
    }
    RsfFilePanelState* state = new RsfFilePanelState();
    state->token = token;
    state->panel = panel;
    state->filter = refFilter;
    g_file_tokens[token] = state;
    g_file_panels[panel] = token;
    panel->Show();
    return token;
}

int32_t rsf_haiku_file_finish(uint64_t token, char* out, int32_t cap)
{
    auto it = g_file_tokens.find(token);
    if (it == g_file_tokens.end())
        return -1;
    RsfFilePanelState* state = it->second;
    bool accepted = state->accepted;
    std::string result = state->result;
    BFilePanel* panelPtr = state->panel;
    if (rsf_dispose_file_state(state)) {
        g_file_panels.erase(panelPtr);
        g_file_tokens.erase(it);
    } else {
        // Keep the state registered for a retry/dispose after the window
        // lock becomes available.
        return -1;
    }
    if (!accepted)
        return -1;
    if (out != nullptr && cap > 0) {
        int32_t copy = std::min<int32_t>((int32_t)result.size(), cap - 1);
        if (copy > 0)
            std::memcpy(out, result.data(), (size_t)copy);
        out[std::max(0, copy)] = '\0';
    }
    return (int32_t)result.size();
}

static uint64_t rsf_store_native_dialog(RsfNativeDialog* dialog)
{
    if (dialog == nullptr)
        return 0;
    uint64_t token = dialog->fToken;
    g_native_dialogs[token] = dialog;
    dialog->ShowCenteredAndFocus();
    return token;
}

uint64_t rsf_haiku_color_begin(uint64_t parentHandle, int32_t r, int32_t g,
    int32_t b)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    rgb_color initial = make_color(r, g, b);
    uint64_t token = rsf_next_token();
    RsfColorDialog* dialog = new RsfColorDialog(token, parent, initial);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_color_finish(uint64_t token, int32_t* r, int32_t* g,
    int32_t* b)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return 0;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return 0;
    int32_t accepted = dialog->fAccepted ? 1 : 0;
    rgb_color color = dialog->fColor;
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (r != nullptr)
        *r = color.red;
    if (g != nullptr)
        *g = color.green;
    if (b != nullptr)
        *b = color.blue;
    return accepted;
}

uint64_t rsf_haiku_font_begin(uint64_t parentHandle, const char* family,
    int32_t size, int32_t bold, int32_t italic, int32_t underline,
    int32_t strikeout)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    RsfFontDialog* dialog = new RsfFontDialog(token, parent, family, size,
        bold != 0, italic != 0, underline != 0, strikeout != 0);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_font_finish(uint64_t token, char* family, int32_t cap,
    int32_t* size, int32_t* bold, int32_t* italic, int32_t* underline,
    int32_t* strikeout)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return 0;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return 0;
    int32_t accepted = dialog->fAccepted ? 1 : 0;
    int32_t outSize = 12;
    int32_t outBold = 0, outItalic = 0, outUnderline = 0, outStrike = 0;
    std::string outFamily;
    if (RsfFontDialog* fontDialog = dynamic_cast<RsfFontDialog*>(dialog)) {
        outFamily = fontDialog->fFamily;
        outSize = fontDialog->fSize;
        outBold = fontDialog->fBold ? 1 : 0;
        outItalic = fontDialog->fItalic ? 1 : 0;
        outUnderline = fontDialog->fUnderline ? 1 : 0;
        outStrike = fontDialog->fStrikeout ? 1 : 0;
    }
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (family != nullptr && cap > 0) {
        int32_t copy = std::min<int32_t>((int32_t)outFamily.size(),
            cap - 1);
        if (copy > 0)
            std::memcpy(family, outFamily.data(), (size_t)copy);
        family[std::max(0, copy)] = '\0';
    }
    if (size != nullptr)
        *size = outSize;
    if (bold != nullptr)
        *bold = outBold;
    if (italic != nullptr)
        *italic = outItalic;
    if (underline != nullptr)
        *underline = outUnderline;
    if (strikeout != nullptr)
        *strikeout = outStrike;
    return accepted;
}

uint64_t rsf_haiku_input_text_begin(uint64_t parentHandle, const char* title,
    const char* label, const char* initial, int32_t password)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    RsfTextInputDialog* dialog = new RsfTextInputDialog(token, parent, title,
        label, initial, password != 0);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_input_text_finish(uint64_t token, char* out, int32_t cap)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return -1;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return -1;
    bool accepted = dialog->fAccepted;
    std::string text = dialog->fText;
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (!accepted)
        return -1;
    if (out != nullptr && cap > 0) {
        int32_t copy = std::min<int32_t>((int32_t)text.size(), cap - 1);
        if (copy > 0)
            std::memcpy(out, text.data(), (size_t)copy);
        out[std::max(0, copy)] = '\0';
    }
    return (int32_t)text.size();
}

uint64_t rsf_haiku_input_int_begin(uint64_t parentHandle, const char* title,
    const char* label, int64_t initial, int64_t min, int64_t max,
    int64_t step)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    RsfIntInputDialog* dialog = new RsfIntInputDialog(token, parent, title,
        label, initial, min, max, step);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_input_int_finish(uint64_t token, int64_t* out)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return 0;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return 0;
    int32_t accepted = dialog->fAccepted ? 1 : 0;
    int64_t value = dialog->fInt;
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (out != nullptr)
        *out = value;
    return accepted;
}

uint64_t rsf_haiku_input_double_begin(uint64_t parentHandle, const char* title,
    const char* label, double initial, double min, double max,
    int32_t decimals)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    RsfDoubleInputDialog* dialog = new RsfDoubleInputDialog(token, parent,
        title, label, initial, min, max, decimals);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_input_double_finish(uint64_t token, double* out)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return 0;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return 0;
    int32_t accepted = dialog->fAccepted ? 1 : 0;
    double value = dialog->fDouble;
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (out != nullptr)
        *out = value;
    return accepted;
}

uint64_t rsf_haiku_input_item_begin(uint64_t parentHandle, const char* title,
    const char* label, const char* text, int32_t textLen,
    const int32_t* spans, int32_t count, int32_t current, int32_t editable)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    std::vector<std::string> items = parse_spans(text, textLen, spans, count);
    RsfItemInputDialog* dialog = new RsfItemInputDialog(token, parent,
        title, label, items, current, editable != 0);
    return rsf_store_native_dialog(dialog);
}

int32_t rsf_haiku_input_item_finish(uint64_t token, int32_t* outIndex)
{
    auto it = g_native_dialogs.find(token);
    if (it == g_native_dialogs.end())
        return 0;
    RsfNativeDialog* dialog = it->second;
    if (dialog->LockWithTimeout(3000000) != B_OK)
        return 0;
    int32_t accepted = dialog->fAccepted ? 1 : 0;
    int32_t index = dialog->fIndex;
    g_native_dialogs.erase(it);
    dialog->Quit();
    if (outIndex != nullptr)
        *outIndex = index;
    return accepted;
}

void rsf_haiku_dialog_dispose(uint64_t token)
{
    auto it = g_native_dialogs.find(token);
    if (it != g_native_dialogs.end()) {
        RsfNativeDialog* dialog = it->second;
        if (rsf_safe_destroy_window(dialog, true))
            g_native_dialogs.erase(it);
    }
    auto fileIt = g_file_tokens.find(token);
    if (fileIt != g_file_tokens.end()) {
        RsfFilePanelState* state = fileIt->second;
        BFilePanel* panelPtr = state->panel;
        if (rsf_dispose_file_state(state)) {
            g_file_panels.erase(panelPtr);
            g_file_tokens.erase(fileIt);
        }
    }
}

uint64_t rsf_haiku_progress_open(uint64_t parentHandle, const char* title,
    const char* label, int64_t min, int64_t max, int32_t cancelable)
{
    RsfWindow* parent = rsf_parent_window(parentHandle);
    uint64_t token = rsf_next_token();
    RsfProgressWindow* window = new RsfProgressWindow(token, parent, title,
        label, min, max, cancelable != 0);
    g_progress_windows[token] = window;
    window->Show();
    return token;
}

void rsf_haiku_progress_set(uint64_t token, int64_t value, const char* label)
{
    auto it = g_progress_windows.find(token);
    if (it == g_progress_windows.end())
        return;
    RsfProgressWindow* window = it->second;
    if (window->LockWithTimeout(1000000) == B_OK) {
        window->SetProgress(value, label);
        window->Unlock();
    }
}

int32_t rsf_haiku_progress_cancelled(uint64_t token)
{
    auto it = g_progress_windows.find(token);
    if (it == g_progress_windows.end())
        return 0;
    return it->second->fCancelled.load() ? 1 : 0;
}

int32_t rsf_haiku_progress_close(uint64_t token)
{
    auto it = g_progress_windows.find(token);
    if (it == g_progress_windows.end())
        return 0;
    RsfProgressWindow* window = it->second;
    bool cancelled = window->fCancelled.load();
    if (rsf_safe_destroy_window(window, true))
        g_progress_windows.erase(it);
    return cancelled ? 1 : 0;
}

uint64_t rsf_haiku_popup_begin(void)
{
    RsfPopUpMenu* menu = new RsfPopUpMenu("rsfusion-context", false, false);
    return reinterpret_cast<uint64_t>(menu);
}

uint64_t rsf_haiku_popup_menu_create(uint64_t parentMenu, const char* label)
{
    (void)parentMenu;
    BMenu* menu = new BMenu(label != nullptr ? label : "");
    return reinterpret_cast<uint64_t>(menu);
}

void rsf_haiku_popup_add_item(uint64_t menuHandle, const char* label,
    int32_t topIndex, int32_t checked, const char* shortcut,
    const char* tooltip, const uint8_t* iconData, int32_t iconLen)
{
    (void)tooltip;
    BMenu* menu = reinterpret_cast<BMenu*>(menuHandle);
    if (menu == nullptr)
        return;
    BBitmap* icon = nullptr;
    if (iconData != nullptr && iconLen > 0) {
        BBitmap* decoded = decode_png(iconData, iconLen);
        icon = decoded != nullptr ? scale_bitmap(decoded, 16) : nullptr;
        delete decoded;
    }
    RsfPickMenuItem* item = new RsfPickMenuItem(
        label != nullptr ? label : "", topIndex, checked, icon);
    if (shortcut != nullptr && shortcut[0] != '\0') {
        int32_t key = 0, cp = 0;
        uint32_t mods = 0;
        char displayChar = 0;
        uint32_t displayMods = 0;
        if (rsf_parse_shortcut_text(shortcut, key, cp, mods, displayChar,
                displayMods) && displayChar != 0) {
            item->SetShortcut(displayChar, displayMods);
        }
    }
    menu->AddItem(item);
}

void rsf_haiku_popup_add_separator(uint64_t menuHandle)
{
    BMenu* menu = reinterpret_cast<BMenu*>(menuHandle);
    if (menu != nullptr)
        menu->AddSeparatorItem();
}

void rsf_haiku_popup_add_submenu(uint64_t parentHandle, uint64_t submenuHandle)
{
    BMenu* parent = reinterpret_cast<BMenu*>(parentHandle);
    BMenu* submenu = reinterpret_cast<BMenu*>(submenuHandle);
    if (parent == nullptr || submenu == nullptr)
        return;
    parent->AddItem(submenu);
}

uint64_t rsf_haiku_popup_show(uint64_t menuHandle, uint64_t windowHandle)
{
    RsfPopUpMenu* menu = reinterpret_cast<RsfPopUpMenu*>(menuHandle);
    if (menu == nullptr)
        return 0;
    BPoint screenPoint(200.0f, 200.0f);
    auto it = g_windows.find(windowHandle);
    if (it != g_windows.end() && it->second->fContent != nullptr) {
        RsfWindow* window = it->second;
        if (window->LockWithTimeout(3000000) == B_OK) {
            BPoint where(100.0f, 100.0f);
            uint32 buttons = 0;
            window->fContent->GetMouse(&where, &buttons, false);
            screenPoint = window->fContent->ConvertToScreen(where);
            window->Unlock();
        }
    }
    std::shared_ptr<RsfPopupState> state = std::make_shared<RsfPopupState>();
    state->menu = menu;
    state->where = screenPoint;
    RsfPopupThreadData* threadData = new RsfPopupThreadData();
    threadData->state = state;
    uint64_t token = rsf_next_token();
    state->thread = spawn_thread(rsf_popup_track_thread, "rsfusion-popup",
        B_NORMAL_PRIORITY, threadData);
    if (state->thread < 0) {
        // state's destructor frees the menu exactly once.
        delete threadData;
        return 0;
    }
    g_popups[token] = state;
    if (resume_thread(state->thread) != B_OK) {
        kill_thread(state->thread);
        status_t unused = B_OK;
        while (wait_for_thread(state->thread, &unused) == B_INTERRUPTED) {
        }
        state->thread = -1;
        g_popups.erase(token);
        // The thread was never resumed, so it did not own threadData.
        delete threadData;
        return 0;
    }
    return token;
}

int32_t rsf_haiku_popup_poll(uint64_t token, int32_t* outIndex)
{
    auto it = g_popups.find(token);
    if (it == g_popups.end())
        return 1;
    std::shared_ptr<RsfPopupState> state = it->second;
    std::lock_guard<std::mutex> lock(state->mutex);
    if (!state->done)
        return 0;
    if (outIndex != nullptr)
        *outIndex = state->index;
    return 1;
}

int32_t rsf_haiku_popup_take(uint64_t token, int32_t* outIndex)
{
    auto it = g_popups.find(token);
    if (it == g_popups.end())
        return 0;
    std::shared_ptr<RsfPopupState> state = it->second;
    bool done = false;
    int32_t index = -1;
    {
        std::lock_guard<std::mutex> lock(state->mutex);
        done = state->done;
        index = state->index;
    }
    if (done) {
        rsf_join_popup_thread(state);
    } else {
        rsf_cancel_and_join_popup(state);
    }
    g_popups.erase(it);
    if (outIndex != nullptr)
        *outIndex = index;
    return done ? 1 : 0;
}

void rsf_haiku_popup_dispose(uint64_t token)
{
    auto it = g_popups.find(token);
    if (it == g_popups.end())
        return;
    std::shared_ptr<RsfPopupState> state = it->second;
    g_popups.erase(it);
    rsf_cancel_and_join_popup(state);
}

uint64_t rsf_haiku_snapshot_window(uint64_t window, const char* path)
{
    return rsf_capture_window_to_png(window, path) ? 1 : 0;
}

int32_t rsf_haiku_wait_event(RsfHaikuEvent* out, int32_t timeoutMs)
{
    std::unique_lock<std::mutex> lock(g_queue_mutex);
    if (g_events.empty()) {
        if (timeoutMs < 0) {
            g_queue_cv.wait(lock, [] { return !g_events.empty(); });
        } else if (timeoutMs > 0) {
            g_queue_cv.wait_for(lock, std::chrono::milliseconds(timeoutMs),
                [] { return !g_events.empty(); });
        }
    }
    if (g_events.empty())
        return 0;
    if (out != nullptr)
        *out = g_events.front();
    g_events.pop_front();
    return 1;
}

void rsf_haiku_post_wake(void)
{
    RsfHaikuEvent event{};
    event.kind = RSF_EV_WAKE;
    enqueue_event(event);
}

void rsf_haiku_pump_app_messages(void)
{
    if (g_app != nullptr)
        g_app->Pump();
}

void rsf_haiku_clear_events(void)
{
    std::lock_guard<std::mutex> lock(g_queue_mutex);
    g_events.clear();
}

} // extern "C"
