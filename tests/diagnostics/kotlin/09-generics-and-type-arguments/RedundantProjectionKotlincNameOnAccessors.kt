class Consumer<in T>

@get:Suppress("REDUNDANT_PROJECTION")
var getterOnly: Consumer<String>? = null
    get() {
        val suppressed: Consumer<in String>? = field
        return suppressed
    }
    set(value) {
        val visible: Consumer<in String>? = value
        //~^ K09018 setter-outside-getter-scope
        field = visible
    }

@set:Suppress("REDUNDANT_PROJECTION")
var setterOnly: Consumer<String>? = null
    get() {
        val visible: Consumer<in String>? = field
        //~^ K09018 getter-outside-setter-scope
        return visible
    }
    set(value) {
        val suppressed: Consumer<in String>? = value
        field = suppressed
    }

@property:Suppress("REDUNDANT_PROJECTION")
val property: Consumer<in String>? = null

@get:Suppress("REDUNDANT_PROJECTION")
@set:Suppress("REDUNDANT_PROJECTION")
@field:Suppress("REDUNDANT_PROJECTION")
var defaultAccessors: Consumer<in String>? = null
//~^ K09018 property-outside-accessor-and-field-scopes
