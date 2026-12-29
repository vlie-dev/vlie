//! tests: J15037 default-value-in-annotation-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=338b1b78fbde98b3
@interface Settings {
    String value() default "";
    int[] sizes() default {};
}
interface Greeter {
    default String greet() { return "hi"; }
}
