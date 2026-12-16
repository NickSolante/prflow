export default function handler(req: any, res: any) {
  res.status(200).json({ visits: 0, window: req.query.window });
}
