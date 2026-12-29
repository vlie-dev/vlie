//! tests: J15028 text-block-value
//! expect: none
//! verdict: javac 27.0.1.1 accept h=60d3b30d1d242719
class Models {
    @interface Model {
        String code() default "";

        String[] codes() default {};
    }

    static final String PREFIX = """
        prefix
        """;

    @Model(code = """
        class Sample {}
        """)
    void block() {}

    @Model(code = """
        a\tb \
        c""")
    void escapes() {}

    @Model(codes = {"x", """
        y
        """})
    void inArray() {}

    @Model(code = PREFIX + """
        suffix
        """)
    void concatenated() {}
}
