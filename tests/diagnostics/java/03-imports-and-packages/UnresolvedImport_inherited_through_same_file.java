//! verdict: javac 25.0.5 reject h=3dca443d464439b3 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:13
package p;
import p.Derived.Inner;
//~^ J03001 member-type-inherited-through-a-class-of-the-same-file
class Base { static class Inner {} }
class Derived extends Base {}
class Use { Inner i; }
//          ^^^^^ J06007
