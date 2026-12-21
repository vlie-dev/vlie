//! verdict: javac 25.0.5 reject h=759d6a9ed19d1cad compiler.err.annotation.type.not.applicable@5:1
import java.lang.annotation.Target;
import static java.lang.annotation.ElementType.METHOD;
@Target(METHOD) @interface OnMethod {}
@OnMethod class C {}
//~^ J15002 static-imported-target-constant
