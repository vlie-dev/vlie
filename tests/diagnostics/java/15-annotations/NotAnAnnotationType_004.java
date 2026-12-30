//! verdict: javac 27.0.1.1 reject h=4b0fe8bd13d954b8 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:2
class Outer { public @interface Marker {} }
@Outer.Marker class Ok {}
@Outer class Bad {}
//~^ J15005 enclosing-class-of-nested-annotation
