//! expect: none
//! tests: J01029 void-without-class
//! tests: J01015 super-without-member
//! verdict: javac 27.0.1.1 accept h=6150215f37489745
class Voids {
    Class<?> literal = void.class;

    @Override
    public String toString() {
        Runnable reference = super::hashCode;
        return super.toString() + reference;
    }
}
