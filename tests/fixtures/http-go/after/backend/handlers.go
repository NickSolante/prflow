package main

import "net/http"

func createUser(w http.ResponseWriter, r *http.Request) {
	admin := r.FormValue("admin") == "true"
	if admin {
		w.Header().Set("X-Admin", "1")
	}
	w.WriteHeader(http.StatusCreated)
}
