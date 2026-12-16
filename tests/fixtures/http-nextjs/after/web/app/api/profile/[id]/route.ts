export async function PUT(req: Request, ctx: { params: { id: string } }) {
  const { name, bio } = await req.json();
  return Response.json({ id: ctx.params.id, name, bio });
}
