//! verdict: javac 25.0.5 reject h=fdaf0ebb84693353 compiler.err.illegal.array.creation.both.dimension.and.initialization@3:31
class Arrays {
    int[] values = new int[2] {1, 2};
//~^ J01078 size-and-initializer
}
