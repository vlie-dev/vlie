//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=1856dc36e48f550a compiler.warn.has.been.deprecated@7:5 compiler.warn.has.been.deprecated@7:22 compiler.warn.has.been.deprecated.for.removal@7:46
// A qualifying class in an annotation's class literal is attributed too.
@Deprecated class Old { static class Inner {} }
class Outer { @Deprecated(forRemoval=true) static class Gone {} }
@interface A { Class<?>[] value(); }
@A({Old.Inner.class, Old.Inner[].class, Outer.Gone.class})
//~^ J30002 annotation-class-literal-qualifier
//~^^ J30002 annotation-class-literal-qualifier
//~^^^ J30001 annotation-class-literal
class C {}
