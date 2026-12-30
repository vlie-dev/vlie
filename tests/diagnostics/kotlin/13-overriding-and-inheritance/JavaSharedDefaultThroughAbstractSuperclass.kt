//! tests: K13006 java-shared-default-through-abstract-superclass
//! verdict: kotlinc 2.4.20 accept h=277e6f9699366cc3
//! expect: none
// ===== file: Task.java =====
public interface Task {
    default boolean active() { return true; }
    void run();
}
// ===== file: Parent.java =====
public abstract class Parent implements Task {
    @Override public boolean active() { return false; }
}
// ===== file: Handler.java =====
public interface Handler extends Task {
    abstract class Base extends Parent implements Handler {
        public Base(int mode) {}
        public abstract void handle(String input);
        public abstract static class Async extends Base {
            public Async() { super(0); }
        }
        @Override public void run() {}
    }
}
// ===== file: Use.kt =====
class Blocking : Handler.Base(1) {
    override fun handle(input: String) {}
}
class NonBlocking : Handler.Base.Async() {
    override fun handle(input: String) {}
}
