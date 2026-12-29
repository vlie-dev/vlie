class Container {
    companion object {
        class Comparable {
            class Child : Comparable()
                       // ^^^^^^^^^^ K13016
        }
    }
}
