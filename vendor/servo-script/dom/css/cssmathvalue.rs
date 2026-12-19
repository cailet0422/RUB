/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Typed OM numeric expressions. Operands retain their original
//! DOM identity so later changes to a CSSUnitValue are observed by .to(),
//! serialization and style map writes. Only dimensions are immutable.
use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::{Reflector, reflect_dom_object, reflect_dom_object_with_proto};
use style::typed_om::NumericBaseType as Dimension;
use style::typed_om::{MathValue, NumericType, NumericValue};
use style::values::generics::Optional;

use super::cssnumericvalue::CSSNumericValue;
use super::cssunitvalue::CSSUnitValue;
use crate::dom::bindings::codegen::Bindings::CSSMathValueBinding::{
    CSSMathOperator as Op, CSSMathValueMethods,
};
use crate::dom::bindings::codegen::Bindings::CSSNumericArrayBinding::CSSNumericArrayMethods;
use crate::dom::bindings::codegen::Bindings::CSSNumericValueBinding::{
    CSSNumericBaseType as Base, CSSNumericType,
};
use crate::dom::bindings::codegen::UnionTypes::DoubleOrCSSNumericValue as Numberish;
use crate::dom::bindings::error::{Error, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::globalscope::GlobalScope;

// Limit the expanded graph, not only the number of immediate operands.
// Sharing a subtree many times must not cause exponential traversal.
const MAX_DEPTH: u16 = 64;
const MAX_NODES: usize = 8192;

pub(super) fn incompatible() -> Error {
    Error::Type(c"Incompatible CSS numeric values".to_owned())
}

pub(super) fn rectify(
    cx: &mut JSContext,
    global: &GlobalScope,
    n: Numberish,
) -> DomRoot<CSSNumericValue> {
    match n {
        Numberish::CSSNumericValue(v) => v,
        Numberish::Double(v) => {
            DomRoot::upcast(CSSUnitValue::new(cx, global, None, v, "number".into()))
        }
    }
}

#[dom_struct]
pub(crate) struct CSSNumericArray {
    reflector: Reflector,
    values: Vec<Dom<CSSNumericValue>>,
}
pub(crate) mod cssnumericarray {
    pub(crate) use super::CSSNumericArray;
}

impl CSSNumericArrayMethods<crate::DomTypeHolder> for CSSNumericArray {
    fn Length(&self) -> u32 {
        self.values.len() as u32
    }
    fn IndexedGetter(&self, index: u32) -> Option<DomRoot<CSSNumericValue>> {
        self.values
            .get(index as usize)
            .map(|v| DomRoot::from_ref(&**v))
    }
}

#[dom_struct]
pub(crate) struct CSSMathValue {
    base: CSSNumericValue,
    op: Op,
    array: Dom<CSSNumericArray>,
    #[no_trace]
    #[ignore_malloc_size_of = "A fixed-size array of dimension exponents"]
    ty: NumericType,
    nodes: usize,
    depth: u16,
}

impl CSSMathValue {
    fn new_inherited(
        cx: &mut JSContext,
        global: &GlobalScope,
        op: Op,
        args: &[DomRoot<CSSNumericValue>],
    ) -> Fallible<Self> {
        if args.is_empty() {
            return Err(Error::Syntax(Some(
                "A math function needs at least one argument".into(),
            )));
        }
        let mut nodes = 1;
        let mut depth = 1;
        for arg in args {
            if let Some(m) = arg.downcast::<Self>() {
                nodes += m.nodes;
                depth = depth.max(m.depth + 1);
            } else {
                nodes += 1;
            }
            if nodes > MAX_NODES || depth > MAX_DEPTH {
                return Err(Error::Type(
                    c"CSS numeric expression too complex".to_owned(),
                ));
            }
        }
        let types = args
            .iter()
            .map(|v| v.dimension())
            .collect::<Fallible<Vec<_>>>()?;
        let ty = match op {
            Op::Invert => {
                let mut ty = types[0].clone();
                ty.invert();
                ty
            }
            Op::Product => NumericType::multiply_types(types.iter()).map_err(|_| incompatible())?,
            _ => NumericType::add_types(types.iter()).map_err(|_| incompatible())?,
        };
        let array = reflect_dom_object(
            cx,
            Box::new(CSSNumericArray {
                reflector: Reflector::new(),
                values: args.iter().map(|x| Dom::from_ref(&**x)).collect(),
            }),
            global,
        );
        Ok(Self {
            base: CSSNumericValue::new_inherited(),
            ty,
            op,
            nodes,
            depth,
            array: Dom::from_ref(&*array),
        })
    }
    pub(super) fn values(&self) -> &[Dom<CSSNumericValue>] {
        &self.array.values
    }
    fn item(&self, i: usize) -> DomRoot<CSSNumericValue> {
        DomRoot::from_ref(&*self.values()[i])
    }

    pub(super) fn create(
        cx: &mut JSContext,
        global: &GlobalScope,
        op: Op,
        args: Vec<DomRoot<CSSNumericValue>>,
    ) -> Fallible<DomRoot<CSSNumericValue>> {
        Ok(match op {
            Op::Sum => DomRoot::upcast(CSSMathSum::create(cx, global, None, &args)?),
            Op::Product => DomRoot::upcast(CSSMathProduct::create(cx, global, None, &args)?),
            Op::Min => DomRoot::upcast(CSSMathMin::create(cx, global, None, &args)?),
            Op::Max => DomRoot::upcast(CSSMathMax::create(cx, global, None, &args)?),
            Op::Clamp if args.len() == 3 => {
                DomRoot::upcast(CSSMathClamp::create(cx, global, None, &args)?)
            }
            Op::Negate if args.len() == 1 => {
                DomRoot::upcast(CSSMathNegate::create(cx, global, None, &args)?)
            }
            Op::Invert if args.len() == 1 => {
                DomRoot::upcast(CSSMathInvert::create(cx, global, None, &args)?)
            }
            _ => return Err(incompatible()),
        })
    }

    pub(super) fn numeric_type(&self) -> CSSNumericType {
        let field = |dim| {
            let exponent = self.ty.exponent(dim);
            (exponent != 0).then_some(exponent)
        };
        let mut out = CSSNumericType::empty();
        out.length = field(Dimension::Length);
        out.angle = field(Dimension::Angle);
        out.time = field(Dimension::Time);
        out.frequency = field(Dimension::Frequency);
        out.resolution = field(Dimension::Resolution);
        out.flex = field(Dimension::Flex);
        out.percent = field(Dimension::Percent);
        if let Optional::Some(hint) = self.ty.percent_hint() {
            out.percentHint = Some(match hint {
                Dimension::Length => Base::Length,
                Dimension::Angle => Base::Angle,
                Dimension::Time => Base::Time,
                Dimension::Frequency => Base::Frequency,
                Dimension::Resolution => Base::Resolution,
                Dimension::Flex => Base::Flex,
                Dimension::Percent => Base::Percent,
            });
        }
        out
    }

    pub(super) fn serialize(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, true, false);
        out
    }
    fn write(&self, out: &mut String, top: bool, parens: bool) {
        let function = match self.op {
            Op::Min => "min(",
            Op::Max => "max(",
            Op::Clamp => "clamp(",
            _ if top => "calc(",
            _ if parens => "(",
            _ => "",
        };
        out.push_str(function);
        let group = matches!(self.op, Op::Min | Op::Max | Op::Clamp);
        if self.op == Op::Negate {
            out.push('-');
        }
        if self.op == Op::Invert {
            out.push_str("1 / ");
        }
        for (i, arg) in self.values().iter().enumerate() {
            let mut value = &**arg;
            if i > 0 {
                let child = value.downcast::<Self>();
                match (self.op, child) {
                    (Op::Sum, Some(m)) if m.op == Op::Negate => {
                        out.push_str(" - ");
                        value = &m.values()[0];
                    }
                    (Op::Product, Some(m)) if m.op == Op::Invert => {
                        out.push_str(" / ");
                        value = &m.values()[0];
                    }
                    (Op::Sum, _) => out.push_str(" + "),
                    (Op::Product, _) => out.push_str(" * "),
                    _ => out.push_str(", "),
                }
            }
            if let Some(unit) = value.downcast::<CSSUnitValue>() {
                out.push_str(&unit.serialize());
            } else if let Some(math) = value.downcast::<Self>() {
                math.write(out, false, !group);
            }
        }
        if !function.is_empty() {
            out.push(')');
        }
    }
}

impl CSSMathValueMethods<crate::DomTypeHolder> for CSSMathValue {
    fn Operator(&self) -> Op {
        self.op
    }
}

impl CSSNumericValue {
    pub(super) fn dimension(&self) -> Fallible<NumericType> {
        if let Some(m) = self.downcast::<CSSMathValue>() {
            return Ok(m.ty.clone());
        }
        let v = self.downcast::<CSSUnitValue>().ok_or_else(incompatible)?;
        NumericType::try_from_unit(v.unit_name()).map_err(|_| incompatible())
    }

    pub(super) fn same_value(&self, other: &CSSNumericValue) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        if let Some(unit) = self.downcast::<CSSUnitValue>() {
            return other
                .downcast::<CSSUnitValue>()
                .is_some_and(|v| unit.equals(v));
        }
        let (Some(a), Some(b)) = (
            self.downcast::<CSSMathValue>(),
            other.downcast::<CSSMathValue>(),
        ) else {
            return false;
        };
        a.op == b.op
            && a.values().len() == b.values().len()
            && a.values()
                .iter()
                .zip(b.values())
                .all(|(x, y)| x.same_value(y))
    }

    // Build a JS graph only after parsing has released the declaration lock.
    pub(super) fn from_typed(
        cx: &mut JSContext,
        global: &GlobalScope,
        n: &NumericValue,
        depth: u16,
    ) -> Option<DomRoot<Self>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (op, args): (Op, &[NumericValue]) = match n {
            NumericValue::Unit(u) => {
                let unit = match u.unit_str() {
                    "%" => "percent",
                    "" => "number",
                    s => s,
                };
                let value = Finite::new(u.value.to_string().parse().ok()?)?;
                return Some(DomRoot::upcast(CSSUnitValue::new(
                    cx,
                    global,
                    None,
                    value,
                    unit.to_ascii_lowercase(),
                )));
            }
            NumericValue::Math(m) => match m {
                MathValue::Sum(v) => (Op::Sum, &v.values),
                MathValue::Product(v) => (Op::Product, &v.values),
                MathValue::Min(v) => (Op::Min, &v.values),
                MathValue::Max(v) => (Op::Max, &v.values),
                MathValue::Clamp(v) => (Op::Clamp, &v.values[..]),
                MathValue::Negate(v) => (Op::Negate, std::slice::from_ref(&*v.value)),
                MathValue::Invert(v) => (Op::Invert, std::slice::from_ref(&*v.value)),
            },
        };
        if args.len() > MAX_NODES {
            return None;
        }
        let args = args
            .iter()
            .map(|arg| Self::from_typed(cx, global, arg, depth + 1))
            .collect::<Option<_>>()?;
        CSSMathValue::create(cx, global, op, args).ok()
    }
}

macro_rules! math_class {
    ($module:ident, $name:ident, $op:ident, $binding:ident, $methods:ident, $($body:item),+ $(,)?) => {
        pub(crate) mod $module {
            pub(crate) use super::$name;
        }
        #[dom_struct]
        pub(crate) struct $name {
            base: CSSMathValue,
        }
        impl $name {
            pub(super) fn create(cx:&mut JSContext,global:&GlobalScope,proto:Option<HandleObject>,args:&[DomRoot<CSSNumericValue>])->Fallible<DomRoot<Self>> {
                let base=CSSMathValue::new_inherited(cx,global,Op::$op,args)?;
                Ok(reflect_dom_object_with_proto(cx,Box::new(Self{base}),global,proto))
            }
            fn construct(cx:&mut JSContext,global:&GlobalScope,proto:Option<HandleObject>,args: Vec<Numberish>)->Fallible<DomRoot<Self>> {
                if args.len()>MAX_NODES {return Err(incompatible());}
                let values: Vec<_> = args.into_iter().map(|v|rectify(cx,global,v)).collect();
                Self::create(cx,global,proto,&values)
            }
        }
        impl crate::dom::bindings::codegen::Bindings::$binding::$methods<crate::DomTypeHolder> for $name {
            $($body)+
        }
    }
}
macro_rules! list {
    ($module:ident, $name:ident, $op:ident, $binding:ident, $methods:ident) => {
        math_class!(
            $module,
            $name,
            $op,
            $binding,
            $methods,
            fn Constructor(
                cx: &mut JSContext,
                global: &GlobalScope,
                proto: Option<HandleObject>,
                args: Vec<Numberish>,
            ) -> Fallible<DomRoot<Self>> {
                Self::construct(cx, global, proto, args)
            },
            fn Values(&self) -> DomRoot<CSSNumericArray> {
                DomRoot::from_ref(&*self.base.array)
            }
        );
    };
}
macro_rules! unary {
    ($module:ident, $name:ident, $op:ident, $binding:ident, $methods:ident) => {
        math_class!(
            $module,
            $name,
            $op,
            $binding,
            $methods,
            fn Constructor(
                cx: &mut JSContext,
                global: &GlobalScope,
                proto: Option<HandleObject>,
                arg: Numberish,
            ) -> Fallible<DomRoot<Self>> {
                Self::construct(cx, global, proto, vec![arg])
            },
            fn Value(&self) -> DomRoot<CSSNumericValue> {
                self.base.item(0)
            }
        );
    };
}
list!(
    cssmathsum,
    CSSMathSum,
    Sum,
    CSSMathSumBinding,
    CSSMathSumMethods
);
list!(
    cssmathproduct,
    CSSMathProduct,
    Product,
    CSSMathProductBinding,
    CSSMathProductMethods
);
list!(
    cssmathmin,
    CSSMathMin,
    Min,
    CSSMathMinBinding,
    CSSMathMinMethods
);
list!(
    cssmathmax,
    CSSMathMax,
    Max,
    CSSMathMaxBinding,
    CSSMathMaxMethods
);
unary!(
    cssmathnegate,
    CSSMathNegate,
    Negate,
    CSSMathNegateBinding,
    CSSMathNegateMethods
);
unary!(
    cssmathinvert,
    CSSMathInvert,
    Invert,
    CSSMathInvertBinding,
    CSSMathInvertMethods
);
math_class!(
    cssmathclamp,
    CSSMathClamp,
    Clamp,
    CSSMathClampBinding,
    CSSMathClampMethods,
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        lower: Numberish,
        value: Numberish,
        upper: Numberish,
    ) -> Fallible<DomRoot<Self>> {
        Self::construct(cx, global, proto, vec![lower, value, upper])
    },
    fn Lower(&self) -> DomRoot<CSSNumericValue> {
        self.base.item(0)
    },
    fn Value(&self) -> DomRoot<CSSNumericValue> {
        self.base.item(1)
    },
    fn Upper(&self) -> DomRoot<CSSNumericValue> {
        self.base.item(2)
    }
);
