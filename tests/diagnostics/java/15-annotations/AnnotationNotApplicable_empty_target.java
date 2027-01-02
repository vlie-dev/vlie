//! verdict: javac 27.0.1.1 reject h=bcb3ea1e3c033142 compiler.err.annotation.type.not.applicable@4:1
import java.lang.annotation.Target;
@Target({}) @interface Never {}
@Never class C {}
// ^ J15002 empty-target
