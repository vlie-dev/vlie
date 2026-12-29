//! tests: J04007 auxiliary-class-in-a-later-class-header
//! tests: J04007 auxiliary-class-in-the-first-class-header
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=d502dfa5778cd1a1 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@27:2 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@27:9 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:19 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:34 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:34 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:39 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:55 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:55 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@28:61 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@32:6 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@32:13 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:28 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:28 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:33 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:49 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:49 compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file@34:55
// javac marks a class auxiliary only when TypeEnter completes its header.
// The first class a file completes checks its annotations and its raw
// supertypes before that, so whether they warn depends on whether the
// auxiliary class's file came first; javac's verdict here, with Y.java
// first, warns on them, and Vlie leaves them out (ADR-0580). The type
// arguments of a supertype and a bound are checked once the headers are
// complete, and the nested `N`, completed after `U`, sees the classes `U`'s
// header named marked auxiliary. A class literal in an annotation's value,
// `Arg3.class`, is not checked yet.
// ===== file: p/Y.java =====
package p;
public class Y {}
@interface Marker { Class<?> value(); }
class Base<X> {}
interface Iface<X> {}
class Bound {}
class Arg {}
class Arg2 {}
class Arg3 {}
class Arg4 {}
// ===== file: p/U.java =====
package p;
@Marker(Arg3.class)
class U<T extends Bound> extends Base<Arg> implements Iface<Arg2> {
//~^ J04007 auxiliary-class-in-a-later-class-header
//~^^ J04007 auxiliary-class-in-a-later-class-header
//~^^^ J04007 auxiliary-class-in-a-later-class-header
    @Marker(Arg4.class)
    //~^ J04007 auxiliary-class-in-a-later-class-header
    static class N extends Base<Arg> implements Iface<Arg2> {
    //~^ J04007 auxiliary-class-in-a-later-class-header
    //~^^ J04007 auxiliary-class-in-a-later-class-header
    //~^^^ J04007 auxiliary-class-in-a-later-class-header
    //~^^^^ J04007 auxiliary-class-in-a-later-class-header
    }
}
