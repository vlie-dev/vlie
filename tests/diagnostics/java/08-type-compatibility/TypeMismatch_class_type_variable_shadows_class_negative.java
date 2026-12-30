//! tests: J08001 class-type-variable-shadows-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c61dda6c916ccb95
import java.util.List;

class Item {}

class Box<Item> {
    Item held;

    Box(Item first) {
        Item copy = first;
        held = copy;
    }

    Item get() {
        Item found = held;
        return found;
    }

    class Inner {
        Item peek() {
            Item seen = held;
            return seen;
        }
    }

    Runnable task() {
        return new Runnable() {
            public void run() {
                Item inAnonymous = held;
                held = inAnonymous;
            }
        };
    }
}

class Pair<List> {
    List value;

    List take() {
        List kept = value;
        return kept;
    }
}

class Base {
    static class Entry {}
}

class Sub<Entry> extends Base {
    Entry entry;

    Entry take() {
        Entry inherited = entry;
        return inherited;
    }
}

class Own<Entry> {
    static class Entry {
        void only() {}
    }

    void use() {
        Entry member = new Entry();
        member.only();
    }
}
