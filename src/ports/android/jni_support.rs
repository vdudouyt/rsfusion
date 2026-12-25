//! Cached JNI access helpers for the Rust-side Android framework calls.
//!
//! Every class lookup, method id and field id is cached once and reused across
//! calls. All helpers return `Result<_, String>` and clear any pending Java
//! exception before returning an error, so no exception can escape into the
//! Java host.

use jni::objects::{
    GlobalRef, JFieldID, JMethodID, JObject, JStaticFieldID, JStaticMethodID, JString, JValue,
    JValueOwned,
};
use jni::signature::{JavaType, Primitive, ReturnType};
use jni::sys::{jboolean, jvalue};
use jni::JNIEnv;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

struct JniCache {
    classes: HashMap<&'static str, GlobalRef>,
    methods: HashMap<(&'static str, &'static str, &'static str), JMethodID>,
    static_methods: HashMap<(&'static str, &'static str, &'static str), JStaticMethodID>,
    fields: HashMap<(&'static str, &'static str, &'static str), JFieldID>,
    static_fields: HashMap<(&'static str, &'static str, &'static str), JStaticFieldID>,
}

impl JniCache {
    fn new() -> Self {
        Self {
            classes: HashMap::new(),
            methods: HashMap::new(),
            static_methods: HashMap::new(),
            fields: HashMap::new(),
            static_fields: HashMap::new(),
        }
    }
}

fn cache() -> &'static RwLock<JniCache> {
    static CACHE: OnceLock<RwLock<JniCache>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(JniCache::new()))
}

fn describe_exception(env: &mut JNIEnv, context: &str) -> String {
    let mut message = context.to_string();
    if env.exception_check().unwrap_or(false) {
        let mut details = String::new();
        if let Ok(throwable) = env.exception_occurred() {
            // Clear the pending exception before any further JNI calls: ART
            // aborts if most JNI methods are invoked with an exception pending.
            let _ = env.exception_clear();
            if let Ok(class) = env.get_object_class(&throwable) {
                if let Ok(name) = env.call_method(&class, "getName", "()Ljava/lang/String;", &[]) {
                    if let Ok(obj) = name.l() {
                        let string = JString::from(obj);
                        details = env
                            .get_string(&string)
                            .ok()
                            .map(String::from)
                            .unwrap_or_default();
                    }
                }
            }
            if let Ok(msg_val) = env.call_method(&throwable, "getMessage", "()Ljava/lang/String;", &[]) {
                if let Ok(obj) = msg_val.l() {
                    if !obj.is_null() {
                        let string = JString::from(obj);
                        let text: Option<String> = env.get_string(&string).ok().map(String::from);
                        if let Some(text) = text {
                            details.push_str(": ");
                            details.push_str(&text);
                        }
                    }
                }
            }
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
        }
        if !details.is_empty() {
            message.push_str(&format!(" (Java exception {details})"));
        } else {
            message.push_str(" (Java exception cleared)");
        }
    }
    message
}

fn jni_failure(env: &mut JNIEnv, context: &str, err: impl std::fmt::Display) -> String {
    if env.exception_check().unwrap_or(false) {
        describe_exception(env, context)
    } else {
        format!("{context}: {err}")
    }
}

fn class_ref(env: &mut JNIEnv, class: &'static str) -> Result<GlobalRef, String> {
    if let Ok(cache) = cache().read() {
        if let Some(reference) = cache.classes.get(class) {
            return Ok(reference.clone());
        }
    }
    let local = env
        .find_class(class)
        .map_err(|err| jni_failure(env, &format!("find_class({class})"), err))?;
    let global = env
        .new_global_ref(&local)
        .map_err(|err| jni_failure(env, &format!("new_global_ref({class})"), err))?;
    if let Ok(mut cache) = cache().write() {
        cache.classes.insert(class, global.clone());
    }
    Ok(global)
}

fn method_id(
    env: &mut JNIEnv,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JMethodID, String> {
    if let Ok(cache) = cache().read() {
        if let Some(&id) = cache.methods.get(&(class, name, sig)) {
            return Ok(id);
        }
    }
    // Hold a global class reference for the lifetime of the cached method id.
    let class_ref = class_ref(env, class)?;
    let id = env
        .get_method_id(&class_ref, name, sig)
        .map_err(|err| jni_failure(env, &format!("get_method_id({class}.{name}{sig})"), err))?;
    if let Ok(mut cache) = cache().write() {
        cache.methods.insert((class, name, sig), id);
    }
    Ok(id)
}

fn static_method_id(
    env: &mut JNIEnv,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JStaticMethodID, String> {
    if let Ok(cache) = cache().read() {
        if let Some(&id) = cache.static_methods.get(&(class, name, sig)) {
            return Ok(id);
        }
    }
    let class_ref = class_ref(env, class)?;
    let id = env
        .get_static_method_id(&class_ref, name, sig)
        .map_err(|err| {
            jni_failure(
                env,
                &format!("get_static_method_id({class}.{name}{sig})"),
                err,
            )
        })?;
    if let Ok(mut cache) = cache().write() {
        cache.static_methods.insert((class, name, sig), id);
    }
    Ok(id)
}

fn field_id(
    env: &mut JNIEnv,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JFieldID, String> {
    if let Ok(cache) = cache().read() {
        if let Some(&id) = cache.fields.get(&(class, name, sig)) {
            return Ok(id);
        }
    }
    let class_ref = class_ref(env, class)?;
    let id = env
        .get_field_id(&class_ref, name, sig)
        .map_err(|err| jni_failure(env, &format!("get_field_id({class}.{name}:{sig})"), err))?;
    if let Ok(mut cache) = cache().write() {
        cache.fields.insert((class, name, sig), id);
    }
    Ok(id)
}

fn static_field_id(
    env: &mut JNIEnv,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JStaticFieldID, String> {
    if let Ok(cache) = cache().read() {
        if let Some(&id) = cache.static_fields.get(&(class, name, sig)) {
            return Ok(id);
        }
    }
    let class_ref = class_ref(env, class)?;
    let id = env
        .get_static_field_id(&class_ref, name, sig)
        .map_err(|err| {
            jni_failure(
                env,
                &format!("get_static_field_id({class}.{name}:{sig})"),
                err,
            )
        })?;
    if let Ok(mut cache) = cache().write() {
        cache.static_fields.insert((class, name, sig), id);
    }
    Ok(id)
}

fn return_type(sig: &str) -> Result<ReturnType, String> {
    let bytes = sig.as_bytes();
    let close = sig
        .rfind(')')
        .ok_or_else(|| format!("invalid JNI signature {sig}"))?;
    let ret = &sig[close + 1..];
    let first = ret.as_bytes().first().copied();
    Ok(match first {
        Some(b'V') => ReturnType::Primitive(Primitive::Void),
        Some(b'Z') => ReturnType::Primitive(Primitive::Boolean),
        Some(b'B') => ReturnType::Primitive(Primitive::Byte),
        Some(b'C') => ReturnType::Primitive(Primitive::Char),
        Some(b'S') => ReturnType::Primitive(Primitive::Short),
        Some(b'I') => ReturnType::Primitive(Primitive::Int),
        Some(b'J') => ReturnType::Primitive(Primitive::Long),
        Some(b'F') => ReturnType::Primitive(Primitive::Float),
        Some(b'D') => ReturnType::Primitive(Primitive::Double),
        Some(b'L') | Some(b'[') => ReturnType::Object,
        _ => {
            let _ = bytes;
            return Err(format!("unsupported JNI return type in {sig}"));
        }
    })
}

fn to_jni_args(args: &[JValue]) -> Vec<jvalue> {
    args.iter().map(|value| value.as_jni()).collect()
}

/// Call an instance method using cached ids.
pub(super) fn call_method<'local>(
    env: &mut JNIEnv<'local>,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<JValueOwned<'local>, String> {
    let id = method_id(env, class, name, sig)?;
    let ret = return_type(sig)?;
    let raw = to_jni_args(args);
    // SAFETY: the cached method id belongs to the cached class reference, the
    // signature determines the return type, and callers pass matching args.
    unsafe { env.call_method_unchecked(obj, id, ret, &raw) }
        .map_err(|err| jni_failure(env, &format!("{class}.{name}{sig}"), err))
}

/// Call a static method using cached ids.
pub(super) fn call_static_method<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<JValueOwned<'local>, String> {
    let id = static_method_id(env, class, name, sig)?;
    let ret = return_type(sig)?;
    let raw = to_jni_args(args);
    let class_ref = class_ref(env, class)?;
    // SAFETY: cached static id, matching signature and args.
    unsafe {
        env.call_static_method_unchecked(&class_ref, id, ret, &raw)
    }
    .map_err(|err| jni_failure(env, &format!("{class}.{name}{sig}"), err))
}

/// Construct a new Java object using a cached `<init>` method id.
pub(super) fn new_object<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<JObject<'local>, String> {
    let id = method_id(env, class, "<init>", sig)?;
    let raw = to_jni_args(args);
    let class_ref = class_ref(env, class)?;
    // SAFETY: cached constructor id for this class, matching signature and args.
    unsafe { env.new_object_unchecked(&class_ref, id, &raw) }
        .map_err(|err| jni_failure(env, &format!("new {class}{sig}"), err))
}

pub(super) fn get_field<'local>(
    env: &mut JNIEnv<'local>,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JValueOwned<'local>, String> {
    let id = field_id(env, class, name, sig)?;
    let ty = return_type(&format!("(){}", sig))?;
    env.get_field_unchecked(obj, id, ty)
        .map_err(|err| jni_failure(env, &format!("get_field {class}.{name}"), err))
}

pub(super) fn set_field(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    value: JValue,
) -> Result<(), String> {
    let id = field_id(env, class, name, sig)?;
    env.set_field_unchecked(obj, id, value)
        .map_err(|err| jni_failure(env, &format!("set_field {class}.{name}"), err))
}

pub(super) fn get_static_field<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
) -> Result<JValueOwned<'local>, String> {
    let id = static_field_id(env, class, name, sig)?;
    let ty = java_type(sig)?;
    let class_ref = class_ref(env, class)?;
    env.get_static_field_unchecked(&class_ref, id, ty)
        .map_err(|err| jni_failure(env, &format!("get_static_field {class}.{name}"), err))
}

fn java_type(sig: &str) -> Result<JavaType, String> {
    let first = sig.as_bytes().first().copied();
    Ok(match first {
        Some(b'Z') => JavaType::Primitive(Primitive::Boolean),
        Some(b'B') => JavaType::Primitive(Primitive::Byte),
        Some(b'C') => JavaType::Primitive(Primitive::Char),
        Some(b'S') => JavaType::Primitive(Primitive::Short),
        Some(b'I') => JavaType::Primitive(Primitive::Int),
        Some(b'J') => JavaType::Primitive(Primitive::Long),
        Some(b'F') => JavaType::Primitive(Primitive::Float),
        Some(b'D') => JavaType::Primitive(Primitive::Double),
        Some(b'L') => JavaType::Object(sig.to_string()),
        Some(b'[') => JavaType::Array(Box::new(JavaType::Object("java/lang/Object".to_string()))),
        _ => return Err(format!("unsupported JNI field type {sig}")),
    })
}

pub(super) fn class_object<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
) -> Result<GlobalRef, String> {
    class_ref(env, class)
}

pub(super) fn jstring<'local>(
    env: &mut JNIEnv<'local>,
    text: &str,
) -> Result<JString<'local>, String> {
    env.new_string(text)
        .map_err(|err| jni_failure(env, "new_string", err))
}

pub(super) fn jobject_array<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    values: &[String],
) -> Result<JObject<'local>, String> {
    let array = env
        .new_object_array(values.len() as i32, class, JObject::null())
        .map_err(|err| jni_failure(env, "new_object_array", err))?;
    for (index, value) in values.iter().enumerate() {
        let string = jstring(env, value)?;
        let string_obj: JObject = string.into();
        env.set_object_array_element(&array, index as i32, &string_obj)
            .map_err(|err| jni_failure(env, "set_object_array_element", err))?;
        let _ = env.delete_local_ref(string_obj);
    }
    Ok(array.into())
}

pub(super) fn string_array<'local>(
    env: &mut JNIEnv<'local>,
    values: &[String],
) -> Result<JObject<'local>, String> {
    jobject_array(env, "java/lang/String", values)
}

pub(super) fn byte_array<'local>(
    env: &mut JNIEnv<'local>,
    bytes: &[u8],
) -> Result<JObject<'local>, String> {
    let array = env
        .byte_array_from_slice(bytes)
        .map_err(|err| jni_failure(env, "byte_array_from_slice", err))?;
    Ok(array.into())
}

pub(super) fn int_array<'local>(
    env: &mut JNIEnv<'local>,
    values: &[i32],
) -> Result<JObject<'local>, String> {
    let array = env
        .new_int_array(values.len() as i32)
        .map_err(|err| jni_failure(env, "new_int_array", err))?;
    if !values.is_empty() {
        env.set_int_array_region(&array, 0, values)
            .map_err(|err| jni_failure(env, "set_int_array_region", err))?;
    }
    Ok(array.into())
}




pub(super) fn object_array<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    values: &[JObject<'local>],
) -> Result<JObject<'local>, String> {
    let array = env
        .new_object_array(values.len() as i32, class, JObject::null())
        .map_err(|err| jni_failure(env, "new_object_array", err))?;
    for (index, value) in values.iter().enumerate() {
        env.set_object_array_element(&array, index as i32, value)
            .map_err(|err| jni_failure(env, "set_object_array_element", err))?;
    }
    Ok(array.into())
}

pub(super) fn to_string(env: &mut JNIEnv, obj: &JObject<'_>) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    let value = env
        .call_method(obj, "toString", "()Ljava/lang/String;", &[])
        .ok()?;
    let str_obj = value.l().ok()?;
    if str_obj.is_null() {
        return None;
    }
    let string = JString::from(str_obj);
    env.get_string(&string).ok().map(|s| String::from(s))
}

pub(super) fn ret_void(value: JValueOwned) -> Result<(), String> {
    value.v().map_err(|err| format!("JNI return type mismatch: {err}"))
}

pub(super) fn ret_int(value: JValueOwned) -> Result<i32, String> {
    value.i().map_err(|err| format!("JNI return type mismatch: {err}"))
}

pub(super) fn ret_long(value: JValueOwned) -> Result<i64, String> {
    value.j().map_err(|err| format!("JNI return type mismatch: {err}"))
}

pub(super) fn ret_float(value: JValueOwned) -> Result<f32, String> {
    value.f().map_err(|err| format!("JNI return type mismatch: {err}"))
}


pub(super) fn ret_bool(value: JValueOwned) -> Result<bool, String> {
    value.z().map_err(|err| format!("JNI return type mismatch: {err}"))
}

pub(super) fn ret_object<'local>(value: JValueOwned<'local>) -> Result<JObject<'local>, String> {
    value.l().map_err(|err| format!("JNI return type mismatch: {err}"))
}

pub(super) fn bool_arg(flag: bool) -> jboolean {
    if flag { 1 } else { 0 }
}










/// Wrap an object returned by a local JNI call into a `GlobalRef`.
pub(super) fn global_ref(env: &mut JNIEnv, obj: &JObject<'_>) -> Result<GlobalRef, String> {
    env.new_global_ref(obj)
        .map_err(|err| jni_failure(env, "new_global_ref", err))
}

/// Run `f` inside a fresh JNI local reference frame.
pub(super) fn local_frame<R>(env: &mut JNIEnv, f: impl FnOnce(&mut JNIEnv) -> R) -> R {
    let pushed = env.push_local_frame(128).is_ok();
    let result = f(env);
    if pushed {
        unsafe {
            let _ = env.pop_local_frame(&JObject::null());
        }
    }
    result
}


pub(super) fn class_is(env: &mut JNIEnv, obj: &JObject<'_>, class: &'static str) -> bool {
    match class_ref(env, class) {
        Ok(class_ref) => env.is_instance_of(obj, &class_ref).unwrap_or(false),
        Err(_) => false,
    }
}
