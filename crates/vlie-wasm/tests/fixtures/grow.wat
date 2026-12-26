;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0
(component
  (core module $module
    (memory 1)
    (func $start (drop (memory.grow (i32.const 256))))
    (start $start))
  (core instance (instantiate $module)))
