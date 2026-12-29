//! tests: J13003 same-arguments-spelled-twice
//! verdict: javac 27.0.1.1 reject h=ec376f2aa09580a7 compiler.err.repeated.interface@3:56
class Spelled implements Comparable<String>, Comparable<java.lang.String> {
//                                                     ^^^^^^^^^^^^^^^^^^ J13003 same-arguments-spelled-twice
    public int compareTo(String other) {
        return 0;
    }
}
