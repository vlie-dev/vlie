//! verdict: javac 27.0.1.1 reject h=7cef800ecdee036c compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@18:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:33
import java.util.List;

abstract class Task {
    abstract void run();
}

class Owner {
    void build() {
        Task task = new Task() {
            String name;
            List<String> names, grid[];

            @Override
            void run() {
                int a = name;
//                      ^ J08001 anonymous-class-own-field
                int b = names;
//                      ^ J08001 anonymous-class-own-field
                int c = grid;
//                      ^ J08001 anonymous-class-own-field
                Task inner = new Task() {
                    @Override
                    void run() {
                        int d = name;
//                              ^ J08001 anonymous-class-own-field
                    }
                };
            }
        };
    }
}
