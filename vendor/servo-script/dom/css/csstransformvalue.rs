/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mutable CSS transform components shared by parsed styles, constructors,
//! element.style maps and CSS rules. Dimension checks happen before each
//! setter so a failed assignment leaves the original transform intact.
use dom_struct::dom_struct;
use euclid::{Angle, default::Transform3D};
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use std::cell::{Cell, RefCell};
use style::typed_om::{
    NumericValue, PerspectiveValue, TransformComponent as Operation, TransformValue,
};

use super::csskeywordvalue::CSSKeywordValue;
use super::cssmathvalue::{incompatible, rectify};
use super::cssnumericvalue::CSSNumericValue;
use super::cssstylevalue::CSSStyleValue;
use super::cssunitvalue::CSSUnitValue;
use crate::dom::bindings::codegen::Bindings::{
    CSSKeywordValueBinding::CSSKeywordValueMethods,
    CSSMatrixComponentBinding::{CSSMatrixComponentMethods, CSSMatrixComponentOptions},
    CSSPerspectiveBinding::CSSPerspectiveMethods,
    CSSRotateBinding::CSSRotateMethods,
    CSSScaleBinding::CSSScaleMethods,
    CSSSkewBinding::CSSSkewMethods,
    CSSSkewXBinding::CSSSkewXMethods,
    CSSSkewYBinding::CSSSkewYMethods,
    CSSTransformComponentBinding::CSSTransformComponentMethods,
    CSSTransformValueBinding::CSSTransformValueMethods,
    CSSTranslateBinding::CSSTranslateMethods,
};
use crate::dom::bindings::codegen::UnionTypes::{
    CSSNumericValueOrCSSKeywordValueOrString as Perspective, DoubleOrCSSNumericValue as Numberish,
};
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot, MutDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::dommatrix::DOMMatrix;
use crate::dom::dommatrixreadonly::DOMMatrixReadOnly;
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct CSSTransformValue {
    base: CSSStyleValue,
    transforms: RefCell<Vec<Dom<CSSTransformComponent>>>,
}

pub(crate) mod csstransformcomponent {
    pub(crate) use super::CSSTransformComponent;
}
#[dom_struct]
pub(crate) struct CSSTransformComponent {
    reflector: Reflector,
    is_2d: Cell<bool>,
}

macro_rules! component {
    ($name:ident, $module:ident, $($field:ident:$ty:ty),+) => {
        pub(crate) mod $module {pub(crate) use super::$name;}
        #[dom_struct]
        pub(crate) struct $name {
            base:CSSTransformComponent,
            $($field: MutDom<$ty>,)+
        }
        impl $name {
            fn create(cx:&mut JSContext, global:&GlobalScope, proto:Option<HandleObject>, is_2d:bool, $($field:&$ty),+) -> DomRoot<Self> {
                reflect_dom_object_with_proto(cx, Box::new(Self {
                    base: CSSTransformComponent {reflector:Reflector::new(),is_2d:Cell::new(is_2d)},
                    $($field:MutDom::new($field),)+
                }),global,proto)
            }
        }
    }
}

component!(CSSTranslate,csstranslate,x:CSSNumericValue,y:CSSNumericValue,z:CSSNumericValue);
component!(CSSRotate,cssrotate,x:CSSNumericValue,y:CSSNumericValue,z:CSSNumericValue,angle:CSSNumericValue);
component!(CSSScale,cssscale,x:CSSNumericValue,y:CSSNumericValue,z:CSSNumericValue);
component!(CSSSkew,cssskew,ax:CSSNumericValue,ay:CSSNumericValue);
component!(CSSSkewX,cssskewx,ax:CSSNumericValue);
component!(CSSSkewY,cssskewy,ay:CSSNumericValue);
component!(CSSPerspective,cssperspective,length:CSSStyleValue);
component!(CSSMatrixComponent,cssmatrixcomponent,matrix:DOMMatrix);

#[derive(Copy, Clone)]
enum Dimension {
    Length,
    Offset,
    Angle,
    Number,
}

fn check(v: &CSSNumericValue, dim: Dimension) -> ErrorResult {
    let ty = v.dimension()?;
    let valid = match dim {
        Dimension::Length => ty.matches_length(),
        Dimension::Offset => ty.matches_length_percentage(),
        Dimension::Angle => ty.matches_angle(),
        Dimension::Number => ty.matches_number(),
    };
    if valid { Ok(()) } else { Err(incompatible()) }
}
fn number(
    cx: &mut JSContext,
    global: &GlobalScope,
    v: Numberish,
) -> Fallible<DomRoot<CSSNumericValue>> {
    let n = rectify(cx, global, v);
    check(&n, Dimension::Number)?;
    Ok(n)
}
fn constant(
    cx: &mut JSContext,
    global: &GlobalScope,
    n: f64,
    unit: &str,
) -> DomRoot<CSSNumericValue> {
    DomRoot::upcast(CSSUnitValue::new(
        cx,
        global,
        None,
        Finite::new(n).unwrap(),
        unit.into(),
    ))
}
macro_rules! numeric_attr {
    ($getter:ident,$setter:ident,$field:ident,$dim:ident) => {
        fn $getter(&self) -> DomRoot<CSSNumericValue> {
            self.$field.get()
        }
        fn $setter(&self, value: &CSSNumericValue) -> ErrorResult {
            check(value, Dimension::$dim)?;
            self.$field.set(value);
            Ok(())
        }
    };
}
macro_rules! number_attr {
    ($getter:ident,$setter:ident,$field:ident) => {
        fn $getter(&self) -> Numberish {
            Numberish::CSSNumericValue(self.$field.get())
        }
        fn $setter(&self, cx: &mut JSContext, value: Numberish) -> ErrorResult {
            let n = number(cx, &self.global(), value)?;
            self.$field.set(&n);
            Ok(())
        }
    };
}

impl CSSTranslateMethods<crate::DomTypeHolder> for CSSTranslate {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        x: &CSSNumericValue,
        y: &CSSNumericValue,
        z: Option<&CSSNumericValue>,
    ) -> Fallible<DomRoot<Self>> {
        check(x, Dimension::Offset)?;
        check(y, Dimension::Offset)?;
        let zero;
        let is_2d = z.is_none();
        let z = match z {
            Some(z) => {
                check(z, Dimension::Length)?;
                z
            }
            None => {
                zero = constant(cx, global, 0.0, "px");
                &zero
            }
        };
        Ok(Self::create(cx, global, proto, is_2d, x, y, z))
    }
    numeric_attr!(X, SetX, x, Offset);
    numeric_attr!(Y, SetY, y, Offset);
    numeric_attr!(Z, SetZ, z, Length);
}

impl CSSRotateMethods<crate::DomTypeHolder> for CSSRotate {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        angle: &CSSNumericValue,
    ) -> Fallible<DomRoot<Self>> {
        check(angle, Dimension::Angle)?;
        let x = constant(cx, global, 0.0, "number");
        let y = constant(cx, global, 0.0, "number");
        let z = constant(cx, global, 1.0, "number");
        Ok(Self::create(cx, global, proto, true, &x, &y, &z, angle))
    }
    fn Constructor_(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        x: Numberish,
        y: Numberish,
        z: Numberish,
        angle: &CSSNumericValue,
    ) -> Fallible<DomRoot<Self>> {
        check(angle, Dimension::Angle)?;
        let x = number(cx, global, x)?;
        let y = number(cx, global, y)?;
        let z = number(cx, global, z)?;
        Ok(Self::create(cx, global, proto, false, &x, &y, &z, angle))
    }
    number_attr!(X, SetX, x);
    number_attr!(Y, SetY, y);
    number_attr!(Z, SetZ, z);
    numeric_attr!(Angle, SetAngle, angle, Angle);
}

impl CSSScaleMethods<crate::DomTypeHolder> for CSSScale {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        x: Numberish,
        y: Numberish,
        z: Option<Numberish>,
    ) -> Fallible<DomRoot<Self>> {
        let x = number(cx, global, x)?;
        let y = number(cx, global, y)?;
        let is_2d = z.is_none();
        let z = match z {
            Some(v) => number(cx, global, v)?,
            None => constant(cx, global, 1.0, "number"),
        };
        Ok(Self::create(cx, global, proto, is_2d, &x, &y, &z))
    }
    number_attr!(X, SetX, x);
    number_attr!(Y, SetY, y);
    number_attr!(Z, SetZ, z);
}

impl CSSSkewMethods<crate::DomTypeHolder> for CSSSkew {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        ax: &CSSNumericValue,
        ay: &CSSNumericValue,
    ) -> Fallible<DomRoot<Self>> {
        check(ax, Dimension::Angle)?;
        check(ay, Dimension::Angle)?;
        Ok(Self::create(cx, global, proto, true, ax, ay))
    }
    numeric_attr!(Ax, SetAx, ax, Angle);
    numeric_attr!(Ay, SetAy, ay, Angle);
}
impl CSSSkewXMethods<crate::DomTypeHolder> for CSSSkewX {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        ax: &CSSNumericValue,
    ) -> Fallible<DomRoot<Self>> {
        check(ax, Dimension::Angle)?;
        Ok(Self::create(cx, global, proto, true, ax))
    }
    numeric_attr!(Ax, SetAx, ax, Angle);
}
impl CSSSkewYMethods<crate::DomTypeHolder> for CSSSkewY {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        ay: &CSSNumericValue,
    ) -> Fallible<DomRoot<Self>> {
        check(ay, Dimension::Angle)?;
        Ok(Self::create(cx, global, proto, true, ay))
    }
    numeric_attr!(Ay, SetAy, ay, Angle);
}
impl CSSPerspective {
    fn as_value(
        cx: &mut JSContext,
        global: &GlobalScope,
        length: Perspective,
    ) -> Fallible<DomRoot<CSSStyleValue>> {
        let k = match length {
            Perspective::CSSNumericValue(n) => {
                check(&n, Dimension::Length)?;
                return Ok(DomRoot::upcast(n));
            }
            Perspective::CSSKeywordValue(k) => k,
            Perspective::String(s) => CSSKeywordValue::Constructor(cx, global, None, s)?,
        };
        if !k.Value().str().eq_ignore_ascii_case("none") {
            return Err(incompatible());
        }
        Ok(DomRoot::upcast(k))
    }
}
impl CSSPerspectiveMethods<crate::DomTypeHolder> for CSSPerspective {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        length: Perspective,
    ) -> Fallible<DomRoot<Self>> {
        let value = Self::as_value(cx, global, length)?;
        Ok(Self::create(cx, global, proto, false, &value))
    }
    fn Length(&self) -> Perspective {
        let value = self.length.get();
        if let Some(n) = value.downcast::<CSSNumericValue>() {
            Perspective::CSSNumericValue(DomRoot::from_ref(n))
        } else {
            Perspective::CSSKeywordValue(DomRoot::downcast(value).unwrap())
        }
    }
    fn SetLength(&self, cx: &mut JSContext, v: Perspective) -> ErrorResult {
        let length = Self::as_value(cx, &self.global(), v)?;
        self.length.set(&length);
        Ok(())
    }
}
impl CSSMatrixComponentMethods<crate::DomTypeHolder> for CSSMatrixComponent {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        matrix: &DOMMatrixReadOnly,
        options: &CSSMatrixComponentOptions,
    ) -> DomRoot<Self> {
        let copy = DOMMatrix::from_readonly(global, matrix, cx);
        Self::create(
            cx,
            global,
            proto,
            options.is2D.unwrap_or_else(|| matrix.is2D()),
            &copy,
        )
    }
    fn Matrix(&self) -> DomRoot<DOMMatrix> {
        self.matrix.get()
    }
    fn SetMatrix(&self, matrix: &DOMMatrix) {
        self.matrix.set(matrix)
    }
}

type Matrix = Transform3D<f64>;
fn text(v: &MutDom<CSSNumericValue>) -> String {
    v.get().upcast::<CSSStyleValue>().serialize()
}
fn amount(v: &MutDom<CSSNumericValue>, unit: &str) -> Fallible<f64> {
    v.get().convert(unit).map(|v| *v).ok_or_else(incompatible)
}

impl CSSTransformComponent {
    fn serialized(&self) -> String {
        let flat = self.is_2d.get();
        if let Some(t) = self.downcast::<CSSTranslate>() {
            let (x, y) = (text(&t.x), text(&t.y));
            return if flat {
                format!("translate({x}, {y})")
            } else {
                format!("translate3d({x}, {y}, {})", text(&t.z))
            };
        }
        if let Some(t) = self.downcast::<CSSScale>() {
            let (x, y) = (text(&t.x), text(&t.y));
            return if flat {
                format!("scale({x}, {y})")
            } else {
                format!("scale3d({x}, {y}, {})", text(&t.z))
            };
        }
        if let Some(t) = self.downcast::<CSSRotate>() {
            let a = text(&t.angle);
            return if flat {
                format!("rotate({a})")
            } else {
                format!(
                    "rotate3d({}, {}, {}, {a})",
                    text(&t.x),
                    text(&t.y),
                    text(&t.z)
                )
            };
        }
        if let Some(t) = self.downcast::<CSSSkew>() {
            let x = text(&t.ax);
            return if t
                .ay
                .get()
                .downcast::<CSSUnitValue>()
                .is_some_and(|v| v.number() == 0.0)
            {
                format!("skew({x})")
            } else {
                format!("skew({x}, {})", text(&t.ay))
            };
        }
        if let Some(t) = self.downcast::<CSSSkewX>() {
            return format!("skewX({})", text(&t.ax));
        }
        if let Some(t) = self.downcast::<CSSSkewY>() {
            return format!("skewY({})", text(&t.ay));
        }
        if let Some(t) = self.downcast::<CSSPerspective>() {
            let length = t.length.get();
            let value = length.serialize();
            return if length
                .downcast::<CSSUnitValue>()
                .is_some_and(|v| v.number() < 0.0)
            {
                format!("perspective(calc({value}))")
            } else {
                format!("perspective({value})")
            };
        }
        if let Some(t) = self.downcast::<CSSMatrixComponent>() {
            let m = *t.matrix.get().upcast::<DOMMatrixReadOnly>().matrix();
            if flat {
                return format!(
                    "matrix({}, {}, {}, {}, {}, {})",
                    m.m11, m.m12, m.m21, m.m22, m.m41, m.m42
                );
            }
            return format!(
                "matrix3d({})",
                m.to_array().map(|v| v.to_string()).join(", ")
            );
        }
        String::new()
    }

    fn as_matrix(&self) -> Fallible<Matrix> {
        let flat = self.is_2d.get();
        if let Some(t) = self.downcast::<CSSTranslate>() {
            return Ok(Matrix::translation(
                amount(&t.x, "px")?,
                amount(&t.y, "px")?,
                if flat { 0.0 } else { amount(&t.z, "px")? },
            ));
        }
        if let Some(t) = self.downcast::<CSSScale>() {
            return Ok(Matrix::scale(
                amount(&t.x, "number")?,
                amount(&t.y, "number")?,
                if flat { 1.0 } else { amount(&t.z, "number")? },
            ));
        }
        let angle = |v| amount(v, "rad").map(Angle::radians);
        if let Some(t) = self.downcast::<CSSRotate>() {
            let (x, y, z) = if flat {
                (0.0, 0.0, 1.0)
            } else {
                (
                    amount(&t.x, "number")?,
                    amount(&t.y, "number")?,
                    amount(&t.z, "number")?,
                )
            };
            let norm = x.hypot(y).hypot(z);
            if norm == 0.0 {
                return Ok(Matrix::identity());
            }
            return Ok(Matrix::rotation(
                x / norm,
                y / norm,
                z / norm,
                angle(&t.angle)?,
            ));
        }
        let zero = Angle::radians(0.0);
        if let Some(t) = self.downcast::<CSSSkew>() {
            return Ok(Matrix::skew(angle(&t.ax)?, angle(&t.ay)?));
        }
        if let Some(t) = self.downcast::<CSSSkewX>() {
            return Ok(Matrix::skew(angle(&t.ax)?, zero));
        }
        if let Some(t) = self.downcast::<CSSSkewY>() {
            return Ok(Matrix::skew(zero, angle(&t.ay)?));
        }
        if let Some(t) = self.downcast::<CSSPerspective>() {
            let mut m = Matrix::identity();
            if let Some(length) = t.length.get().downcast::<CSSNumericValue>() {
                let px = *length.convert("px").ok_or_else(incompatible)?;
                // Values below 1px are clamped for rendering.
                m.m34 = -1.0 / px.max(1.0);
            }
            return Ok(m);
        }
        if let Some(t) = self.downcast::<CSSMatrixComponent>() {
            let m = *t.matrix.get().upcast::<DOMMatrixReadOnly>().matrix();
            return Ok(if flat {
                Matrix::new_2d(m.m11, m.m12, m.m21, m.m22, m.m41, m.m42)
            } else {
                m
            });
        }
        Err(incompatible())
    }
}
impl CSSTransformComponentMethods<crate::DomTypeHolder> for CSSTransformComponent {
    fn Is2D(&self) -> bool {
        self.is_2d.get()
    }
    fn SetIs2D(&self, v: bool) {
        if self.is::<CSSTranslate>()
            || self.is::<CSSScale>()
            || self.is::<CSSRotate>()
            || self.is::<CSSMatrixComponent>()
        {
            self.is_2d.set(v);
        }
    }
    fn Stringifier(&self) -> DOMString {
        DOMString::from(self.serialized())
    }
    fn ToMatrix(&self, cx: &mut JSContext) -> Fallible<DomRoot<DOMMatrix>> {
        Ok(DOMMatrix::new(
            cx,
            &self.global(),
            self.is_2d.get(),
            self.as_matrix()?,
        ))
    }
}

impl CSSTransformValueMethods<crate::DomTypeHolder> for CSSTransformValue {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        transforms: Vec<DomRoot<CSSTransformComponent>>,
    ) -> Fallible<DomRoot<Self>> {
        if transforms.is_empty() {
            return Err(Error::Type(
                c"A transform requires at least one component".to_owned(),
            ));
        }
        Ok(reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                base: CSSStyleValue::new_inherited(String::new()),
                transforms: RefCell::new(transforms.iter().map(|v| Dom::from_ref(&**v)).collect()),
            }),
            global,
            proto,
        ))
    }
    fn Is2D(&self) -> bool {
        self.transforms.borrow().iter().all(|v| v.is_2d.get())
    }
    fn Length(&self) -> u32 {
        self.transforms.borrow().len() as u32
    }
    fn IndexedGetter(&self, i: u32) -> Option<DomRoot<CSSTransformComponent>> {
        self.transforms
            .borrow()
            .get(i as usize)
            .map(|v| DomRoot::from_ref(&**v))
    }
    fn IndexedSetter(&self, i: u32, value: &CSSTransformComponent) -> ErrorResult {
        let mut list = self.transforms.borrow_mut();
        let i = i as usize;
        if i == list.len() {
            list.push(Dom::from_ref(value));
        } else if let Some(entry) = list.get_mut(i) {
            *entry = Dom::from_ref(value);
        } else {
            return Err(Error::Range(c"Invalid transform index".to_owned()));
        }
        Ok(())
    }
    fn ToMatrix(&self, cx: &mut JSContext) -> Fallible<DomRoot<DOMMatrix>> {
        let mut result = Matrix::identity();
        // CSS post-multiplies in list order. Euclid's then() takes the
        // matrix applied last as its argument.
        for v in self.transforms.borrow().iter() {
            result = v.as_matrix()?.then(&result);
        }
        Ok(DOMMatrix::new(cx, &self.global(), self.Is2D(), result))
    }
}

impl CSSTransformValue {
    pub(super) fn serialize(&self) -> String {
        let mut result = String::new();
        for value in self.transforms.borrow().iter() {
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(&value.serialized());
        }
        result
    }
    pub(super) fn from_typed(
        cx: &mut JSContext,
        global: &GlobalScope,
        transforms: &TransformValue,
    ) -> Option<DomRoot<Self>> {
        let mut parts: Vec<DomRoot<CSSTransformComponent>> = Vec::with_capacity(transforms.len());
        for op in transforms {
            let n = |cx: &mut JSContext, v: &NumericValue| {
                CSSNumericValue::from_typed(cx, global, v, 0)
            };
            parts.push(match op {
                Operation::Translate(t) => {
                    let (x, y, z) = (n(cx, &t.x)?, n(cx, &t.y)?, n(cx, &t.z)?);
                    DomRoot::upcast(CSSTranslate::create(cx, global, None, t.is_2d, &x, &y, &z))
                }
                Operation::Rotate(t) => {
                    let (x, y, z, a) = (n(cx, &t.x)?, n(cx, &t.y)?, n(cx, &t.z)?, n(cx, &t.angle)?);
                    DomRoot::upcast(CSSRotate::create(cx, global, None, t.is_2d, &x, &y, &z, &a))
                }
                Operation::Scale(t) => {
                    let (x, y, z) = (n(cx, &t.x)?, n(cx, &t.y)?, n(cx, &t.z)?);
                    DomRoot::upcast(CSSScale::create(cx, global, None, t.is_2d, &x, &y, &z))
                }
                Operation::Skew(t) => {
                    let (x, y) = (n(cx, &t.ax)?, n(cx, &t.ay)?);
                    DomRoot::upcast(CSSSkew::create(cx, global, None, true, &x, &y))
                }
                Operation::SkewX(v) => {
                    let a = n(cx, v)?;
                    DomRoot::upcast(CSSSkewX::create(cx, global, None, true, &a))
                }
                Operation::SkewY(v) => {
                    let a = n(cx, v)?;
                    DomRoot::upcast(CSSSkewY::create(cx, global, None, true, &a))
                }
                Operation::Perspective(t) => {
                    let value: DomRoot<CSSStyleValue> = match &t.length {
                        PerspectiveValue::Numeric(v) => DomRoot::upcast(n(cx, v)?),
                        PerspectiveValue::Keyword(k) => DomRoot::upcast(
                            CSSKeywordValue::Constructor(cx, global, None, DOMString::from(&*k.0))
                                .ok()?,
                        ),
                    };
                    DomRoot::upcast(CSSPerspective::create(cx, global, None, false, &value))
                }
                Operation::Matrix(t) => {
                    let m = DOMMatrix::new(cx, global, t.is_2d, t.matrix.clone().try_into().ok()?);
                    DomRoot::upcast(CSSMatrixComponent::create(cx, global, None, t.is_2d, &m))
                }
            });
        }
        Self::Constructor(cx, global, None, parts).ok()
    }
}
