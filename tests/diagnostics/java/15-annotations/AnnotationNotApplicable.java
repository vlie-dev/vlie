//! verdict: javac 27.0.1.1 reject h=96bbe7c74c6e2a48 compiler.err.annotation.type.not.applicable@5:11
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
@Target(ElementType.METHOD) @interface OnMethod {}
class C { @OnMethod int field; }
       // ^^^^^^^^^ J15002 field-not-targeted
