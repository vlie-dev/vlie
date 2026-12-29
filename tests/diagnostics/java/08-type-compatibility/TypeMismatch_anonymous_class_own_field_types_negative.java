//! tests: J08001 anonymous-class-own-field-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0026c39a292ad370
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
                String a = name;
                List<String> b = names;
                List<String>[] c = grid;
                Task inner = new Task() {
                    @Override
                    void run() {
                        int d = name.length() + names.size() + grid.length;
                    }
                };
            }
        };
    }
}
