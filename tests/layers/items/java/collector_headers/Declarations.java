public class Declarations {}

interface Documented {
    /** Doc comment on a modifierless method. */
    boolean isEmpty();
}

interface Constants {
    int STATE_IN_USE = 1;
    String greet();
    class Member {}
}

@interface Element {
    String value();
    class Member {}
}

class Owner {
    static class Nested {}
    class Inner {}
    interface MemberInterface {}
    enum MemberEnum { A }
    record MemberRecord(int x) {}
    private int x;
    public static final String NAME = "foo";
    static void main(String args[]) {}
}
