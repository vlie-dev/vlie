//! tests: J54001 off-by-default
//! expect: none
//! release: 11
//! verdict: javac 25.0.5 accept h=aae61122b03f3b0d
class TemporaryObjectOnStringParse {
    int integer(String s) {
        return Integer.valueOf(s).intValue();
    }

    int created(String s) {
        return new Integer(s).intValue();
    }
}
