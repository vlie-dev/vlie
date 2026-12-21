//! tests: J15010 annotation-interface-without-type-parameters
//! expect: none
//! verdict: javac 25.0.5 accept h=abb37097227d26cf
@interface Tagged {
    Class<?> value();
}
