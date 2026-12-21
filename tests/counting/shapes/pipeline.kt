package shapes

class Item(val weight: Int)

class Producer<out T>(val value: T)

class Pipeline(private val items: List<Item>) {
    fun heaviest(): Item? {
        var best: Item? = null
        outer@ for (item in items) {
            inner@ for (other in items) {
                if (other.weight > item.weight) {
                    continue@outer
                }
            }
            best = item
        }
        return best
    }

    fun wrap(producer: Producer<out Item>): Item = producer.value

    fun square(box: Shapes.Square): Shapes.Square {
        val copy: Shapes.Square = box
        return copy
    }

    fun nullable(item: Item??): Int {
        return item?.weight ?: 0
        val unused = 1
    }
}
