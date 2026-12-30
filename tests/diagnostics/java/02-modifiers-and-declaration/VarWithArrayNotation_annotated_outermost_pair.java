//! expect: none
//! verdict: javac 27.0.1.1 accept h=83f61e346457efd6
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface TA {}

class C {
    void m() {
        var@TA[] a = new int[0];
        var b@TA[] = new int[0];
        var c @TA [] [] = new int[0][0];
        var [] d @TA [] = new int[0];
    }
}
