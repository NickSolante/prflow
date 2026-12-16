package main

import (
	"fmt"
	"net/http"
)

func main() {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /users/{id}", showUser)
	mux.HandleFunc("POST /users", createUser)
	http.ListenAndServe(":8080", mux)
}

func showUser(w http.ResponseWriter, r *http.Request) {
	full := r.URL.Query().Get("full") == "1"
	fmt.Fprintf(w, "user %s %v", r.PathValue("id"), full)
}
