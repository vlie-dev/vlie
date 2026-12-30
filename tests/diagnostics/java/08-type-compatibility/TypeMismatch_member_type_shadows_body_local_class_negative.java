//! tests: J08001 member-type-shadows-body-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1a59619f9c9cdd23
// Inside a local class, its member type Item is nearer than the local class
// Item of the body around it (JLS 6.4.1), so `new Item()` there creates the
// member type, whose `name` is an int.
class Shelf {
    void stock() {
        class Item {
            String name;
        }
        class Box {
            class Item {
                int name;
            }

            int fill() {
                Item item = new Item();
                int count = item.name;
                return count;
            }
        }
        String label = new Item().name;
    }
}
