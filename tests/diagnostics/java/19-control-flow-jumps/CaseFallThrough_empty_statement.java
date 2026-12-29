//! tests: J19007 group-of-an-empty-statement
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=eb044fb8ff6057b0 compiler.warn.possible.fall-through.into.case@9:13
class Empties {
    void run(int x) {
        switch (x) {
            case 1:
                ;
            case 2:
            //~^ J19007 group-of-an-empty-statement
                x++;
                break;
            case 3:
            case 4:
                x--;
        }
    }
}
