//! tests: J30001 class-literal-in-annotation-value
//! verdict: javac 27.0.1.1 accept h=feb0d00b96739444 compiler.warn.has.been.deprecated.for.removal@21:22
// A class literal in an annotation's value names its class as a type use,
// on a declaration deprecated for removal too; the declaring class's own
// literal is a use inside its outermost class.
// ===== file: p/Base.java =====
package p;

@Deprecated(forRemoval = true)
public abstract class Base {
}
// ===== file: p/Typed.java =====
package p;

public @interface Typed {
    Class<?>[] value();
}
// ===== file: p/Codec.java =====
package p;

@Typed({Codec.class, Base.class})
//                   ^ J30001 class-literal-in-annotation-value
@Deprecated(forRemoval = true)
public class Codec {
}
