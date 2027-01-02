//! tests: J33048 type-parameter-with-the-name-of-the-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c3ae629fe4ccd055
// A class built for Java 28 that no file names: each `Lib` here is the
// type parameter of the method, which shadows the class of its package.
// ===== file: classfiles/p/Lib.class =====
cafebabe00000048000a0a000200030700040c000500060100106a6176612f6c
616e672f4f626a6563740100063c696e69743e01000328295607000801000570
2f4c6962010004436f6465002100070002000000000001000100050006000100
090000001100010001000000052ab70001b1000000000000
// ===== file: p/Use.java =====
package p;

class Use {
    <Lib> Lib same(Lib a) {
        return a;
    }
}
