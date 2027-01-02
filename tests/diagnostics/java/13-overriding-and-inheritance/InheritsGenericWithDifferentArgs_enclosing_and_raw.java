//! tests: J13002 enclosing-instance-and-raw-arguments
//! verdict: javac 27.0.1.1 reject h=c7fd5340ba3b43b3 compiler.err.cant.inherit.diff.arg@17:1 compiler.err.repeated.interface@17:71 compiler.err.repeated.interface@21:75 compiler.err.cant.inherit.diff.arg@24:1 compiler.err.cant.inherit.diff.arg@27:1 compiler.err.repeated.interface@27:43 compiler.err.cant.inherit.diff.arg@31:1 compiler.err.repeated.interface@38:56 compiler.err.cant.inherit.diff.arg@46:5 compiler.err.repeated.interface@46:55 compiler.err.cant.inherit.diff.arg@54:9 compiler.err.repeated.interface@54:31 compiler.err.cant.inherit.diff.arg@58:9 compiler.err.repeated.interface@61:31
package p;

interface Box<T> {}

class Outer<T> {
    class Inner {}
}

interface RawSub extends Box {}

interface LeftOuter extends Box<Outer<String>.Inner> {}

interface RightOuter extends Box<Outer<Integer>.Inner> {}

class DirectEnclosingConflict implements Box<Outer<String>.Inner>, Box<Outer<Integer>.Inner> {}
//~^ J13002 enclosing-instance-and-raw-arguments
//~^^ J13003 different-parameterizations-repeat

class EquivalentEnclosingSpelling implements Box<Outer<String>.Inner>, Box<p.Outer<java.lang.String>.Inner> {}
//~^ J13003 same-arguments-spelled-twice

class IndirectEnclosingConflict implements LeftOuter, RightOuter {}
//~^ J13002 enclosing-instance-and-raw-arguments

class DirectRawVsParam implements Box, Box<String> {}
//~^ J13002 enclosing-instance-and-raw-arguments
//~^^ J13003 different-parameterizations-repeat

class IndirectRawVsParam implements RawSub, Box<String> {}
//~^ J13002 enclosing-instance-and-raw-arguments

class A {}

interface SubBox<X> extends Box<X> {}

class HeaderSelfMemberNotInScope implements Box<A>, Box<p.A> {
//~^ J13003 same-arguments-spelled-twice
    static class A {}
}

class EnclosingScope {
    static class A {}

    class MemberHeaderUsesOuter implements Box<A>, Box<p.A> {
//~^ J13002 enclosing-instance-and-raw-arguments
//~^^ J13003 different-parameterizations-repeat
        static class A {}
    }
}

class MethodBounds {
    <T, U extends Box<T> & Box<A>> void directMethodConflict() {}
//~^ J13002 enclosing-instance-and-raw-arguments
//~^^ J13003 different-parameterizations-repeat

    <T, U extends SubBox<T> & Box<A>> void indirectMethodConflict() {}
//~^ J13002 enclosing-instance-and-raw-arguments

    <T, U extends Box<T> & Box<T>> void sameMethodBound() {}
//~^ J13003 same-arguments-spelled-twice
}
