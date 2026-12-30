class A {
    static int sum(int... xs) { return 0; }
}
class B {
    static int sum(int[] xs) { return 0; }
}
interface Greeter {
    String greet(String name);
    default String greeting() { return "hi"; }
}
