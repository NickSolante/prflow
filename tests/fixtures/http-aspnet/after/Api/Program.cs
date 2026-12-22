using Api;

var app = WebApplication.Create(args);
var orders = app.MapGroup("/api/orders").WithTags("orders");
orders.MapGet("/", OrderEndpoints.List);
app.Run();
