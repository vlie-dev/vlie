//! tests: J15002 listed-target
//! tests: J15002 no-target-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=687a0fc0e21b0514
import java.lang.annotation.*;
@Target({ElementType.METHOD, ElementType.FIELD}) @interface Both {}
@interface NoTarget {}
class C { @Both int f; @Both void m() {} @NoTarget int g; }
