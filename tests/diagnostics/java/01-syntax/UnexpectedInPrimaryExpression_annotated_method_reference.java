//! tests: J01059 annotated-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8ab1ccf00ba9066d
// An annotation before a method reference's type qualifier, `@A T::new`, is
// a type annotation, so javac's `JavacParser.term3` reads the reference as
// an expression: an argument, the first one included, and a parenthesized
// expression. Brackets after an enhanced `for` variable's name may carry
// annotations too, and add dimensions to its type.
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.lang.ref.WeakReference;
import java.util.function.Function;

class AnnotatedReferences {
    @Target(ElementType.TYPE_USE)
    @interface Mark { }

    static void take(Function<Object, WeakReference<Object>> a, Function<Object, WeakReference<Object>> b) { }

    String[][] rows() { return null; }

    void m() {
        Function<Object, WeakReference<Object>> f = (@Mark WeakReference::new);
        take(@Mark WeakReference::new, @Mark WeakReference::new);
        for (String row @Mark [] : rows()) { }
        for (String cells@Mark[] : rows()) { }
        for (String plain[] : rows()) { }
    }
}
