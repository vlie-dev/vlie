//! tests: J02001 check-in-later-initializer
//! verdict: javac 27.0.1.1 reject h=030fc4188273cf7a compiler.err.array.dimension.missing@5:33
class C {
    void m() {
        var a = 1, b = new int[];
//                     ^ J01079
    }
}
