//! verdict: javac 27.0.1.1 reject h=fd46f7d7bf60c6e1 compiler.err.default.allowed.in.intf.annotation.member@3:12
interface Settings {
    String value() default "";
    //~^ J15037 default-value-in-interface
}
