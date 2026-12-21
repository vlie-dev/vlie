//! verdict: javac 25.0.5 reject h=165448847bfde64b compiler.err.not.exhaustive.statement@6:9
class S {
    enum Color { RED, GREEN }

    void nullNotExhaustive(Color c) {
        switch (c) { case null -> { } case RED -> { } }
//      ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 null-label-enum-statement
    }
}
