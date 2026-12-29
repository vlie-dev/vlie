//! tests: J01101 value-without-name-among-several
//! verdict: javac 27.0.1.1 reject h=b3cd9ccd12a19e62 compiler.err.annotation.value.must.be.name.value@9:8
@interface Label {
    String value() default "";

    String color() default "";
}

@Label("x", color = "red")
//     ^^^ J01101 value-without-name-among-several
class Labelled {}
