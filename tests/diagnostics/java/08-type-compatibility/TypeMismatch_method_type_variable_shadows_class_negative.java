//! tests: J08001 method-type-variable-shadows-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8fdc600748f37c6a
import java.util.List;

class Item {}

class Finder {
    static class Entry {}

    <Item> Item first(List<Item> items) {
        Item found = items.get(0);
        return found;
    }

    <Item> Item[] all(Item[] items) {
        Item[] copy = items;
        Item one = copy[0];
        return copy;
    }

    <Item> void each(List<Item> items) {
        for (Item it : items) {
            Item same = it;
        }
    }

    <Entry> Entry member(Entry e) {
        Entry kept = e;
        return kept;
    }

    <Item> Object local(Item item) {
        class Item {}
        Item mine = new Item();
        return mine;
    }
}
