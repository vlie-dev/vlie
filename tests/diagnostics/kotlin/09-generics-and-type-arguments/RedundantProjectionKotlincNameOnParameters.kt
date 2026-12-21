class Consumer<in T>

class Primary(
    @param:Suppress("REDUNDANT_PROJECTION") val suppressed: Consumer<in String>?,
    val visible: Consumer<in String>?,
    //~^ K09018 sibling-constructor-parameter
)

@setparam:Suppress("REDUNDANT_PROJECTION")
var property: Consumer<in String>? = null
//~^ K09018 property-outside-setter-parameter-scope
    set(value: Consumer<in String>?) {
        val visible: Consumer<in String>? = value
        //~^ K09018 setter-body-outside-setter-parameter-scope
        field = visible
    }
