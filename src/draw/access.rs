//! Tells screen readers and other helpers what a window shows that draws everything itself.
//! It would be an empty one to them.

// Windows names its constants like this, and they are matched below.
#![allow(non_upper_case_globals)]

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IAccPropServices, IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderFragment_Impl,
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, ISelectionItemProvider,
    ISelectionItemProvider_Impl, IToggleProvider, IToggleProvider_Impl, IValueProvider, IValueProvider_Impl,
    NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
    NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling,
    NotificationKind, NotificationKind_ActionCompleted, NotificationProcessing,
    NotificationProcessing_MostRecent, ProviderOptions, ProviderOptions_ServerSideProvider,
    StructureChangeType, StructureChangeType_ChildrenInvalidated, ToggleState, ToggleState_Off,
    ToggleState_On, UIA_AutomationFocusChangedEventId, UIA_AutomationIdPropertyId,
    UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId, UIA_EVENT_ID,
    UIA_EditControlTypeId, UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId,
    UIA_ItemStatusPropertyId, UIA_IsOffscreenPropertyId, UIA_SelectionItemPatternId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_TabItemControlTypeId, UIA_ValuePatternId, UIA_HeadingLevelPropertyId, UIA_InvokePatternId,
    UIA_IsContentElementPropertyId, UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_NamePropertyId, UIA_ProgressBarControlTypeId,
    UIA_RangeValuePatternId, UIA_TextControlTypeId, UIA_TogglePatternId,
    UIA_ToggleToggleStatePropertyId, UiaRect, UIA_PATTERN_ID, UIA_PROPERTY_ID,
};
use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;
use windows_core::{implement, s, IUnknownImpl, w, Error, GUID, HSTRING, IUnknown, Interface, Result, BOOL, BSTR, HRESULT, PCSTR, PCWSTR};

use super::paint::Area;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Role {
    Heading,
    #[default]
    Text,
    Button,
    /// One of several, and whether it is the one that is shown.
    Tab(bool),
    /// Something to type in.
    Field,
    Check(bool),
    /// In percent.
    Progress(f32),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub id: i32,
    /// What programs know it by. Only what can be pressed has one.
    pub key: Option<String>,
    pub role: Role,
    pub name: String,
    pub area: Area,
    pub has_focus: bool,
    /// Cannot be pressed now.
    pub is_off: bool,
    /// What is typed in a field.
    pub value: String,
    /// What the name does not say: a tab that sleeps, plays sound and the like.
    pub status: String,
    pub help: String,
}

/// By the number of a [`Node`].
pub enum Wish {
    Press(i32),
    Focus(i32),
    Write(i32, String),
}

/// What both threads know: Windows asks from its own ones.
struct Shared {
    window: isize,
    now: Mutex<(Vec<Node>, f32)>,
    wish: Box<dyn Fn(Wish) + Send + Sync>,
}

impl Shared {
    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut c_void)
    }

    fn read<T>(&self, look: impl FnOnce(&[Node], f32) -> T) -> T {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        look(&now.0, now.1)
    }
}

/// Nothing there, which is not a failure.
fn nothing<T>() -> Result<T> {
    Err(Error::empty())
}

type ReturnProvider = unsafe extern "system" fn(HWND, WPARAM, LPARAM, *mut c_void) -> LRESULT;
type HostProvider = unsafe extern "system" fn(HWND, *mut *mut c_void) -> HRESULT;
type RaiseEvent = unsafe extern "system" fn(*mut c_void, UIA_EVENT_ID) -> HRESULT;
type RaiseStructure = unsafe extern "system" fn(*mut c_void, StructureChangeType, *mut i32, i32) -> HRESULT;
type RaiseProperty =
    unsafe extern "system" fn(*mut c_void, UIA_PROPERTY_ID, VARIANT, VARIANT) -> HRESULT;
type RaiseNotice = unsafe extern "system" fn(
    *mut c_void,
    NotificationKind,
    NotificationProcessing,
    *mut c_void,
    *mut c_void,
) -> HRESULT;
type IsAnyoneListening = unsafe extern "system" fn() -> BOOL;

/// Looked up when somebody asks: the browser itself never needs it.
fn call<F: Copy>(name: PCSTR) -> Option<F> {
    super::system_call(w!("uiautomationcore.dll"), name)
}

/// Call a field that Windows made itself by a name.
pub fn name_field(field: HWND, name: &str) {
    /// `CAccPropServices` and `PROPID_ACC_NAME`
    const NAMES: GUID = GUID::from_u128(0xb5f8350b_0548_48b1_a6ee_88bd00b4a5e7);
    const NAME: GUID = GUID::from_u128(0x608d3df8_8128_4aa7_a428_f55e49267291);
    let Ok(names) = (unsafe { CoCreateInstance::<_, IAccPropServices>(&NAMES, None, CLSCTX_INPROC_SERVER) }) else {
        return;
    };
    let name = HSTRING::from(name);
    let _ = unsafe { names.SetHwndPropStr(field, OBJID_CLIENT.0 as u32, 0, NAME, &name) };
}

pub struct Access {
    shared: Arc<Shared>,
    /// Windows asked for it, so somebody may listen.
    is_asked: Cell<bool>,
}

impl Access {
    pub fn new(window: HWND, wish: impl Fn(Wish) + Send + Sync + 'static) -> Self {
        let shared = Shared { window: window.0 as isize, now: Mutex::new((Vec::new(), 1.0)), wish: Box::new(wish) };
        Self { shared: Arc::new(shared), is_asked: Cell::new(false) }
    }

    /// The answer to `WM_GETOBJECT`.
    pub fn answer(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        /// `UiaRootObjectId`
        const ROOT: i32 = -25;
        if lparam.0 as i32 != ROOT {
            return None;
        }
        let answer: ReturnProvider = call(s!("UiaReturnRawElementProvider"))?;
        self.is_asked.set(true);
        let root = root(&self.shared);
        Some(unsafe { answer(self.shared.hwnd(), wparam, lparam, root.as_raw()) })
    }

    /// Somebody may listen, so it is worth telling what there is.
    pub fn is_asked(&self) -> bool {
        self.is_asked.get()
    }

    /// The page looks like this now.
    pub fn show(&self, nodes: Vec<Node>, scale: f32) {
        let before = {
            let mut now = self.shared.now.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *now, (nodes.clone(), scale)).0
        };
        let is_heard = || call(s!("UiaClientsAreListening")).is_some_and(|ask: IsAnyoneListening| unsafe { ask() }.as_bool());
        if self.is_asked.get() && before != nodes && is_heard() {
            self.tell(&before, &nodes);
        }
    }

    fn tell(&self, before: &[Node], nodes: &[Node]) {
        let root = root(&self.shared);
        let places = |nodes: &[Node]| nodes.iter().map(|n| (n.id, n.name.clone())).collect::<Vec<_>>();
        if places(before) != places(nodes) {
            if let Some(raise) = call::<RaiseStructure>(s!("UiaRaiseStructureChangedEvent")) {
                let _ = unsafe { raise(root.as_raw(), StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0) };
            }
        }
        // The headline and the line below it are read out when they change.
        let head = |nodes: &[Node]| {
            let texts = nodes.iter().filter(|n| n.key.is_none() && (100..102).contains(&n.id));
            texts.map(|n| n.name.clone()).collect::<Vec<_>>().join(". ")
        };
        if head(before) != head(nodes) {
            // Not before Windows 10 from 2017.
            if let Some(raise) = call::<RaiseNotice>(s!("UiaRaiseNotificationEvent")) {
                let (text, about) = (BSTR::from(head(nodes)), BSTR::from("page"));
                let (kind, how) = (NotificationKind_ActionCompleted, NotificationProcessing_MostRecent);
                let _ = unsafe { raise(root.as_raw(), kind, how, text.as_ptr() as _, about.as_ptr() as _) };
            }
        }
        for node in nodes {
            let old = before.iter().find(|n| n.id == node.id);
            let element = || element(&self.shared, node.id);
            if let (Role::Check(on), Some(Role::Check(was))) = (node.role, old.map(|n| n.role)) {
                if let (true, Some(raise)) = (on != was, call::<RaiseProperty>(s!("UiaRaiseAutomationPropertyChangedEvent"))) {
                    let state = |on: bool| VARIANT::from(toggle_state(on).0);
                    let _ = unsafe { raise(element().as_raw(), UIA_ToggleToggleStatePropertyId, state(was), state(on)) };
                }
            }
            if node.has_focus && !old.is_some_and(|n| n.has_focus) {
                if let Some(raise) = call::<RaiseEvent>(s!("UiaRaiseAutomationEvent")) {
                    let _ = unsafe { raise(element().as_raw(), UIA_AutomationFocusChangedEventId) };
                }
            }
        }
    }
}

fn toggle_state(on: bool) -> ToggleState {
    if on {
        ToggleState_On
    } else {
        ToggleState_Off
    }
}

fn root(shared: &Arc<Shared>) -> IRawElementProviderSimple {
    Root { shared: shared.clone() }.into()
}

fn element(shared: &Arc<Shared>, id: i32) -> IRawElementProviderSimple {
    Element { shared: shared.clone(), id }.into()
}

/// The window as a whole.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root {
    shared: Arc<Shared>,
}

/// Something in it.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    ISelectionItemProvider,
    IValueProvider,
    IRangeValueProvider
)]
struct Element {
    shared: Arc<Shared>,
    id: i32,
}

impl Root_Impl {
    fn child(&self, id: Option<i32>) -> Result<IRawElementProviderFragment> {
        match id {
            Some(id) => element(&self.shared, id).cast(),
            None => nothing(),
        }
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        nothing()
    }

    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        // Windows knows the title and the kind of a window itself.
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        let Some(host) = call::<HostProvider>(s!("UiaHostProviderFromHwnd")) else {
            return nothing();
        };
        let mut made = std::ptr::null_mut();
        unsafe {
            host(self.shared.hwnd(), &mut made).ok()?;
            Ok(IRawElementProviderSimple::from_raw(made))
        }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        self.child(self.shared.read(|nodes, _| match direction {
            NavigateDirection_FirstChild => nodes.first().map(|n| n.id),
            NavigateDirection_LastChild => nodes.last().map(|n| n.id),
            _ => None,
        }))
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        root(&self.shared).cast()
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut at = POINT { x: x as i32, y: y as i32 };
        let _ = unsafe { ScreenToClient(self.shared.hwnd(), &mut at) };
        self.child(self.shared.read(|nodes, scale| {
            let at = (at.x as f32 / scale, at.y as f32 / scale);
            nodes.iter().find(|n| n.area.holds(at)).map(|n| n.id)
        }))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.child(self.shared.read(|nodes, _| nodes.iter().find(|n| n.has_focus).map(|n| n.id)))
    }
}

impl Element_Impl {
    fn read<T>(&self, look: impl FnOnce(&Node, f32) -> T) -> Result<T> {
        // `UIA_E_ELEMENTNOTAVAILABLE`: the page has changed since.
        let gone = Error::from_hresult(HRESULT(0x8004_0201_u32 as i32));
        self.shared.read(|nodes, scale| nodes.iter().find(|n| n.id == self.id).map(|n| look(n, scale))).ok_or(gone)
    }

    fn press(&self) -> Result<()> {
        if self.read(|n, _| n.key.is_some() && !n.is_off)? {
            (self.shared.wish)(Wish::Press(self.id));
        }
        Ok(())
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let has = self.read(|n, _| {
            matches!(
                (n.role, pattern),
                (Role::Button | Role::Tab(_), UIA_InvokePatternId)
                    | (Role::Tab(_), UIA_SelectionItemPatternId)
                    | (Role::Field, UIA_ValuePatternId)
                    | (Role::Check(_), UIA_TogglePatternId)
                    | (Role::Progress(_), UIA_RangeValuePatternId)
            )
        })?;
        match pattern {
            _ if !has => nothing(),
            UIA_InvokePatternId => self.to_interface::<IInvokeProvider>().cast(),
            UIA_TogglePatternId => self.to_interface::<IToggleProvider>().cast(),
            UIA_SelectionItemPatternId => self.to_interface::<ISelectionItemProvider>().cast(),
            UIA_ValuePatternId => self.to_interface::<IValueProvider>().cast(),
            _ => self.to_interface::<IRangeValueProvider>().cast(),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.read(|n, _| match property {
            UIA_NamePropertyId => VARIANT::from(BSTR::from(n.name.as_str())),
            UIA_ControlTypePropertyId => VARIANT::from(
                match n.role {
                    Role::Heading | Role::Text => UIA_TextControlTypeId,
                    Role::Button => UIA_ButtonControlTypeId,
                    Role::Tab(_) => UIA_TabItemControlTypeId,
                    Role::Field => UIA_EditControlTypeId,
                    Role::Check(_) => UIA_CheckBoxControlTypeId,
                    Role::Progress(_) => UIA_ProgressBarControlTypeId,
                }
                .0,
            ),
            // `HeadingLevel1` or none.
            UIA_HeadingLevelPropertyId => VARIANT::from(if n.role == Role::Heading { 80051 } else { 80050 }),
            UIA_AutomationIdPropertyId => {
                VARIANT::from(BSTR::from(n.key.clone().unwrap_or_else(|| format!("text-{}", n.id))))
            }
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(n.key.is_some()),
            UIA_IsEnabledPropertyId => VARIANT::from(!n.is_off),
            UIA_IsOffscreenPropertyId => VARIANT::from(n.area.w <= 0.0),
            UIA_ItemStatusPropertyId => VARIANT::from(BSTR::from(n.status.as_str())),
            UIA_HelpTextPropertyId => VARIANT::from(BSTR::from(n.help.as_str())),
            UIA_SelectionItemIsSelectedPropertyId => VARIANT::from(n.role == Role::Tab(true)),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(n.has_focus),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        nothing()
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_Parent {
            return root(&self.shared).cast();
        }
        let next = self.shared.read(|nodes, _| {
            let at = nodes.iter().position(|n| n.id == self.id)?;
            let to = match direction {
                NavigateDirection_NextSibling => at + 1,
                NavigateDirection_PreviousSibling => at.checked_sub(1)?,
                _ => return None,
            };
            nodes.get(to).map(|n| n.id)
        });
        match next {
            Some(id) => element(&self.shared, id).cast(),
            None => nothing(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        /// `UiaAppendRuntimeId`: Windows puts the number of the window before it.
        const APPEND: i32 = 3;
        unsafe {
            let list = SafeArrayCreateVector(VT_I4, 0, 2);
            for (i, part) in [APPEND, self.id].iter().enumerate() {
                SafeArrayPutElement(list, &(i as i32), std::ptr::from_ref(part).cast())?;
            }
            Ok(list)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        self.read(|Node { area: a, .. }, scale| {
            let mut corner = POINT::default();
            let _ = unsafe { ClientToScreen(self.shared.hwnd(), &mut corner) };
            let far = |v: f32| f64::from(v * scale);
            UiaRect {
                left: f64::from(corner.x) + far(a.x),
                top: f64::from(corner.y) + far(a.y),
                width: far(a.w),
                height: far(a.h),
            }
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        if self.read(|n, _| n.key.is_some())? {
            (self.shared.wish)(Wish::Focus(self.id));
        }
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        root(&self.shared).cast()
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.press()
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.press()
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.read(|n, _| toggle_state(n.role == Role::Check(true)))
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.press()
    }

    fn AddToSelection(&self) -> Result<()> {
        self.press()
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        nothing()
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|n, _| (n.role == Role::Tab(true)).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        nothing()
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, text: &PCWSTR) -> Result<()> {
        let text = unsafe { text.to_string() }.unwrap_or_default();
        (self.shared.wish)(Wish::Write(self.id, text));
        Ok(())
    }

    fn Value(&self) -> Result<BSTR> {
        self.read(|n, _| BSTR::from(n.value.as_str()))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, _: f64) -> Result<()> {
        Ok(())
    }

    fn Value(&self) -> Result<f64> {
        self.read(|n, _| match n.role {
            Role::Progress(percent) => f64::from(percent),
            _ => 0.0,
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(25.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(25.0)
    }
}
