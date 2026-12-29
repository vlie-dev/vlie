//! tests: J09001 type-selected-in-own-supertype-clause
//! verdict: javac 27.0.1.1 reject h=0eec772f6358cb1a compiler.err.type.var.cant.be.deref@9:42 compiler.err.type.var.cant.be.deref@11:47 compiler.err.type.var.cant.be.deref@13:48
// javac attributes a class's supertypes before its type variables have
// bounds, so `T.Q` there selects from nothing even where the bound declares
// `Q`.
class Base<X> {}
interface Shape<X> {}
class Bound { static class Q {} }
class Sub<T extends Bound> extends Base<T.Q> {}
//~^ J09001 type-selected-in-own-supertype-clause
class Impl<T extends Bound> implements Shape<T.Q> {}
//~^ J09001 type-selected-in-own-supertype-clause
interface Sub2<T extends Bound> extends Shape<T.Q> {}
//~^ J09001 type-selected-in-own-supertype-clause
