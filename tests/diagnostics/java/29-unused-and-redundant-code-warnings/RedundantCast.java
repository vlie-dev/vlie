//! tests: J29002 cast-to-its-own-type
//! xlint: cast
//! verdict: javac 25.0.5 accept h=466c4285cba677d6 compiler.warn.redundant.cast@6:23 compiler.warn.redundant.cast@8:22
class Casts {
    void run(String text) {
        String same = (String) text;
        //~^ J29002 cast-to-its-own-type
        int number = (int) 3;
        //~^ J29002 cast-to-its-own-type
    }
}
