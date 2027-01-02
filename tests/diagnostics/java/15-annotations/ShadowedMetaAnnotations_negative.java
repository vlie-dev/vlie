//! tests: J15002 shadowed-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5eaa8d7ee3b750b2
class TYPE {
    @interface Target {}
}

@TYPE.Target @interface Marker {}
@Marker class C { @Marker int field; }
