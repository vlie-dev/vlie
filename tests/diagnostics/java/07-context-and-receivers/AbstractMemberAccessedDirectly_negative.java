//! tests: J07005 concrete-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f6b7bc0d606e481a
class Attrs {} class Fmt {} abstract class Base { abstract Base with(Attrs a); Base with(Fmt f) { return this; } } class Impl extends Base { Base with(Attrs a) { return this; } Base with(Fmt f) { return super.with(f); } }
