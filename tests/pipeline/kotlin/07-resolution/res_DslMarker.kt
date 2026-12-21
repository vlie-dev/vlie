// ===== file: dsl/Marker.kt =====
package com.example.dsl

annotation class HtmlTag

// ===== file: dsl/Html.kt =====
package com.example.dsl

@HtmlTag
class Html {
    val title: String = ""
}

// ===== file: dsl/Head.kt =====
package com.example.dsl

@HtmlTag
class Head {
    val meta: String = ""
}

// ===== file: app/Main.kt =====
package com.example.app

import com.example.dsl.Html
import com.example.dsl.Head

class Builder {
    fun test() {
        val t = Html().title
        val m = Head().meta
    }
}
