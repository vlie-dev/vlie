//! release: 25
//! verdict: javac 25.0.5 reject h=ad4cf26cc1fba59a compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@4:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:13
package p;
import p.Derived.Inner;
//~^ J03001 member-type-inherited-through-a-class-of-the-same-file
class Base { static class Inner {} }
class Derived extends Base {}
class Use { Inner i; }
//          ^^^^^ J06007
