//! verdict: javac 27.0.1.1 reject h=0aff8d95f226d145 compiler.err.cant.resolve(-,kindname.variable)@7:7 compiler.err.annotation.value.must.be.name.value@7:12
@interface Anno {
    String name() default "anon";
    String address() default "here";
}

@Anno(name == "fred", address = "there")
//    ^ J06004 annotation-value-undeclared-name
//    ^ J01101 comparison-among-several
class X { }
