//! verdict: javac 27.0.1.1 reject h=5eb34b6126cf613d compiler.err.array.and.varargs@7:10
// The annotation on the varargs dimension cannot distinguish signatures.
import java.lang.annotation.*;
@Target(ElementType.TYPE_USE) @interface A {}
class Duplicate {
    void f(String @A ... values) {}
    void f(String[] values) {}
//       ^ J05012 annotated-varargs
}
