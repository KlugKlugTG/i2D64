/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Legacy binary-plist nib bootstrap for UIKit windows, views and outlets.

use crate::objc::{msg_send_0, msg_send_1};
use i2d64_core::env::Environment;
use i2d64_core::mem::GuestUSize;
use i2d64_ipa::plist::{parse, Value};
use std::collections::HashMap;
use std::path::Path;

pub(crate) const FRAME_KEYS: [&str; 4] = ["nibX", "nibY", "nibWidth", "nibHeight"];

struct Archive<'a> {
    objects: &'a [Value],
    top: &'a Value,
}

impl<'a> Archive<'a> {
    fn get(&self, index: &Value) -> Option<&'a Value> {
        // The plist reader represents binary-plist UIDs as integers.
        match index {
            Value::Integer(index) => self.objects.get(usize::try_from(*index).ok()?),
            _ => None,
        }
    }

    fn string(&self, record: &Value, key: &str) -> Option<&'a str> {
        self.get(record.get(key)?)?.as_str()
    }

    fn class(&self, record: &Value) -> Option<&'a str> {
        self.get(record.get("$class")?)?.get("$classname")?.as_str()
    }

    fn list(&self, key: &str) -> Option<&'a [Value]> {
        self.get(self.top.get(key)?)?
            .get("NS.objects")?
            .as_array()
            .map(Vec::as_slice)
    }

    fn frame(&self, record: &Value) -> Option<[f64; 4]> {
        fn numbers(text: &str) -> impl Iterator<Item = f64> + '_ {
            text.split(['{', '}', ',', ' '])
                .filter_map(|part| part.parse().ok())
        }
        let mut bounds = numbers(self.string(record, "UIBounds")?);
        let [x, y, width, height] = [
            bounds.next()?,
            bounds.next()?,
            bounds.next()?,
            bounds.next()?,
        ];
        let mut center = self
            .string(record, "UICenter")
            .into_iter()
            .flat_map(numbers);
        let left = center.next().map_or(x, |cx| cx - width / 2.0);
        let top = center.next().map_or(y, |cy| cy - height / 2.0);
        [left, top, width, height]
            .iter()
            .all(|n| n.is_finite())
            .then_some([left, top, width, height])
    }
}

pub(crate) fn load_main_nib(env: &mut Environment, owner: GuestUSize) {
    let Some(path) = env
        .app_bundle
        .as_ref()
        .map(|bundle| bundle.join("Info.plist"))
    else {
        return;
    };
    let Some(info) = std::fs::read(path)
        .ok()
        .and_then(|bytes| parse(&bytes).ok())
    else {
        return;
    };
    if let Some(name) = info.get("NSMainNibFile").and_then(Value::as_str) {
        load_nib(env, name, owner);
    }
}

pub(crate) fn load_nib(env: &mut Environment, name: &str, owner: GuestUSize) {
    let path_name = Path::new(name);
    if path_name.file_name().and_then(|part| part.to_str()) != Some(name) {
        return;
    }
    let Some(bundle) = env.app_bundle.as_ref() else {
        return;
    };
    let nib_name = if name.ends_with(".nib") {
        name.to_owned()
    } else {
        format!("{name}.nib")
    };
    let value = ["", "Base.lproj", "en.lproj"].iter().find_map(|directory| {
        let path = bundle.join(directory).join(&nib_name);
        let path = if path.is_dir() {
            path.join("objects.nib")
        } else {
            path
        };
        let bytes = std::fs::read(path).ok()?;
        parse(&bytes).ok()
    });
    if let Some(value) = value {
        if bind_archive(env, &value, owner).is_some() {
            i2d64_log::log_info!("loaded UIKit nib {nib_name}");
        }
    }
}

fn bind_archive(env: &mut Environment, root: &Value, owner: GuestUSize) -> Option<()> {
    if root.get("$archiver")?.as_str()? != "NSKeyedArchiver" {
        return None;
    }
    let archive = Archive {
        objects: root.get("$objects")?.as_array()?,
        top: root.get("$top")?,
    };
    let records = archive
        .list("UINibObjectsKey")
        .or_else(|| archive.list("UINibTopLevelObjectsKey"))?;
    let mut addresses = HashMap::new();
    let mut created = Vec::new();
    for item in records {
        let Some(record) = archive.get(item) else {
            continue;
        };
        let Some(class) = archive.class(record) else {
            continue;
        };
        let index = item.as_i64()?;
        if addresses.contains_key(&index) {
            continue;
        }
        if class == "UIProxyObject" {
            if archive.string(record, "UIProxiedObjectIdentifier") == Some("IBFilesOwner") {
                addresses.insert(index, owner);
            }
            continue;
        }
        let original = archive
            .string(record, "UIOriginalClassName")
            .unwrap_or(class);
        let class_name = archive.string(record, "UIClassName").unwrap_or(class);
        if !crate::state(env).objc.classes.contains_key(class_name) {
            continue;
        }
        let object = crate::state(env).objc.alloc_object(class_name);
        let initialized = if let Some(frame) = archive.frame(record) {
            let objc = &mut crate::state(env).objc;
            let coder = objc.alloc_object("NSCoder");
            if let Some(state) = objc.objects.get_mut(&coder) {
                for (key, value) in FRAME_KEYS.into_iter().zip(frame) {
                    state.props.insert(key.to_owned(), value.to_bits());
                }
            }
            msg_send_1(env, object, "initWithCoder:", coder)
        } else {
            msg_send_0(env, object, "init")
        };
        if initialized == 0 {
            continue;
        }
        if original == "UIViewController" {
            if let Some(name) = archive.string(record, "UINibName") {
                let objc = &mut crate::state(env).objc;
                let name = objc.alloc_nsstring(name);
                if let Some(object) = objc.objects.get_mut(&initialized) {
                    object.props.insert("nibName".to_string(), name);
                }
            }
        }
        addresses.insert(index, initialized);
        created.push(initialized);
    }

    for item in archive.list("UINibConnectionsKey").unwrap_or_default() {
        let Some(record) = archive.get(item) else {
            continue;
        };
        if archive.class(record) != Some("UIRuntimeOutletConnection") {
            continue;
        }
        let outlet = |key| {
            record
                .get(key)
                .and_then(Value::as_i64)
                .and_then(|index| addresses.get(&index))
                .copied()
        };
        let (Some(source), Some(destination), Some(label)) = (
            outlet("UISource"),
            outlet("UIDestination"),
            archive.string(record, "UILabel"),
        ) else {
            continue;
        };
        let mut chars = label.chars();
        if let Some(first) = chars.next() {
            let setter = format!("set{}{}:", first.to_uppercase(), chars.as_str());
            msg_send_1(env, source, &setter, destination);
        }
    }
    for object in created {
        msg_send_0(env, object, "awakeFromNib");
    }
    Some(())
}
