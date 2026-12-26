# Instalador

Vale para `install/` (`install.sh`, `dev_deps.sh`, `dev_deps.txt`) e os alvos `install`,
`uninstall` e `dev-deps` do `Makefile`.

- `make install` instala só o binário em `$PREFIX/bin/nick` e o manifesto em
  `$PREFIX/share/nick/.nick-install`; nada do checkout é copiado (tudo o que o nick precisa está
  no binário). O prefixo padrão é `$HOME/.local`: sem `sudo`, sem senha. Um prefixo relativo é
  recusado, para nunca gravar num caminho relativo ao cwd.
- A ordem da cópia deixa o binário por último: um binário nunca existe sem os arquivos dele.
- `make uninstall` remove só o que o manifesto lista (nunca `rm -r`): confere todas as linhas antes
  de remover qualquer coisa (só `<prefixo>/bin/nick` ou `<prefixo>/share/nick/...` sem `..`; um
  manifesto alterado nunca remove arquivo fora do prefixo), faz `rm -f` de cada arquivo (o binário
  primeiro, o manifesto por último) e `rmdir` dos diretórios das entradas, do mais fundo para cima,
  até `<prefixo>/share/nick` (nunca `<prefixo>/share/` nem `<prefixo>/bin/`). Sem manifesto,
  diz que nada foi feito e sai com 0 (nunca apaga um `$PREFIX/bin/nick` que não instalou).
- O desinstalador nunca toca no state dir (o banco, os agentes e os logs): a mensagem final diz
  onde ele está, calculado como no Rust (`nick/src/paths.rs`).
- Uma reinstalação por cima de uma instalação antiga remove o que o manifesto antigo lista.
- A suíte `install/tests/test_install.sh` nunca roda o cargo real (o binário vem de `--binary` ou
  de um `cargo` falso, num PATH mínimo com um `sudo` falso que nunca pode ser chamado) e compara a
  árvore instalada com a lista gerada pela regra escrita no teste, não lida do script.
- `make dev-deps` instala as ferramentas de desenvolvimento de `install/dev_deps.txt`
  (`<crate> <versão>` por linha, `#` e linhas vazias ignorados) com `cargo install --locked
  <crate>@<versão>`. A lista é a fonte única da versão: as suítes a leem, e um teste confere que a
  versão não aparece nos scripts. O `dev_deps.sh` valida a lista inteira antes de instalar (linha
  malformada ou crate repetido dá erro com o número da linha). A suíte
  `install/tests/test_dev_deps.sh` nunca roda o `cargo install` real.
