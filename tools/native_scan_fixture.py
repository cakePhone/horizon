from pathlib import Path
for count,files in [(8,32768)]:
 root=Path(f'{count}-{files}')/'horizon-native-mods'
 root.mkdir(parents=True)
 for i in range(count):
  name=f'mod{i:03}'
  p=root/name
  (p/'src').mkdir(parents=True)
  (p/'horizon-mod.toml').write_text(f"""id='{name}'
name='{name}'
version='1.2.3'
api='0.2'
capabilities=['registries']
[native]
game='26.4.1'
horizon='{'a'*40}'
mixins='{'b'*40}'
""")
  (p/'Cargo.toml').write_text(f"[package]\nname='{name}'\nversion='1.2.3'\n")
  (p/'src/lib.rs').write_text("pub fn hooks() {}")
  assets=p/'assets'/name/'models'/'item'
  assets.mkdir(parents=True)
  for j in range(files if i == 0 else 8): (assets/f'{j}.json').write_text('{"parent":"minecraft:item/generated"}')
