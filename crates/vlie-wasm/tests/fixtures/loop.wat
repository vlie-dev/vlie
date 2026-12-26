;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0
(component
  (core module $module
    (func $start (loop $forever (br $forever)))
    (start $start))
  (core instance (instantiate $module)))
