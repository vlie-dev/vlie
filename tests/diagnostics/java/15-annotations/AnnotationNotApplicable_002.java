//! verdict: javac 27.0.1.1 reject h=0529818fa4fbf169 compiler.err.annotation.type.not.applicable@4:11
import java.lang.annotation.*;
@Target(ElementType.TYPE) @interface OnType {}
class C { @OnType void m() {} }
       // ^^^^^^^ J15002 method-not-targeted
