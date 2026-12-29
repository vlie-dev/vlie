//! tests: J15013 distinct-targets
//! expect: none
//! verdict: javac 27.0.1.1 accept h=967b31d26bc54fa3
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.TYPE, ElementType.METHOD, ElementType.TYPE_USE})
@interface Marker {}
