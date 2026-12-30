//! tests: J15006 element-value-annotations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4d60c5c413d168fe
// JLS 9.7.5: repeatability constrains annotations on *the same declaration*.
// Two classes each carrying one `@Mark`, and nested annotations appearing as
// array element *values* of an annotation, are not repeats of each other.
// jackson-databind's SimpleTypeSerializationTest has both shapes.
@interface Attr {
    String value();
}

@interface Mark {
    Attr[] attrs() default {};
}

class T {
    @Mark(attrs = { @Attr("id"), @Attr("extra") })
    static class First {
        public int value = 13;
    }

    @Mark(attrs = { @Attr("id") })
    static class Second {
        public int value = 14;
    }
}
