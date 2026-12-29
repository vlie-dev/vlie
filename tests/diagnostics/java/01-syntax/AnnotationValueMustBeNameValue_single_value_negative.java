//! tests: J01101 single-value
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5faa0414f29dda4
// A lone element may be a bare value, which names the element `value`.
@interface Label {
    String value() default "";

    String color() default "";
}

@Label("x")
class Labelled {}

@Label(value = "y", color = "red")
class Named {}
