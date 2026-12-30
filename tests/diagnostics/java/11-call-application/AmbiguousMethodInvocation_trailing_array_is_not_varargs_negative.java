//! tests: J11006 classpath-trailing-array-is-not-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f051aae6076bf267
import java.lang.invoke.MethodType;

class Signatures {
    static MethodType pair() {
        return MethodType.methodType(void.class, Object.class, Object.class);
    }
}
