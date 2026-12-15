(ns cache.core
  (:require [clojure.string :as str]))

(def cache (atom {}))

(defn compute [key]
  (reduce + 0 (map count (str key))))

(defn fetch [key]
  (if-let [hit (get (deref cache) key)]
    hit
    (let [value (compute key)]
      (swap! cache assoc key value)
      value)))

(defn invalidate [key]
  (swap! cache dissoc key))
