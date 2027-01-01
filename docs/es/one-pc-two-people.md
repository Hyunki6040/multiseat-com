---
title: Cómo usar una PC para dos personas al mismo tiempo
description: Dos usuarios en una PC al mismo tiempo, con dos monitores, dos teclados y dos ratones. Qué necesita, los pasos y cómo abrir dos cuentas de Steam.
lang: es
topic: two-people
---

# Cómo usar una PC para dos personas al mismo tiempo

*Actualizado el 2 de enero de 2027, versión 0.3.0*

Dos personas pueden usar una PC al mismo tiempo si cada una tiene monitor, teclado y ratón, y un programa multiseat le da a cada una su escritorio. Con el programa gratuito multiseatcom, la segunda persona entra en su propia cuenta de Windows en el segundo monitor, mientras la primera sigue con lo suyo.

## Qué necesita

- Una PC con Windows 11 de 64 bits
- Dos monitores
- Dos teclados y dos ratones. Los de la segunda persona deben ser USB, por cable o receptor, no Bluetooth
- Una segunda cuenta de Windows con contraseña

No hace falta otra tarjeta gráfica ni una máquina virtual.

## Los pasos

1. Cree la segunda cuenta en **Configuración → Cuentas → Otros usuarios** e inicie sesión en ella una vez.
2. Descargue y ejecute [multiseatcom](https://github.com/Hyunki6040/multiseat-com/releases/latest).
3. Pulse **Definir cuenta PC 2** y escriba esa cuenta y su contraseña.
4. Pulse **Instalar servicio** y acepte el aviso de administrador.
5. Elija **Dos personas**. Arrastre un monitor, un teclado y un ratón a PC 2.
6. Ponga **Encendido** y pulse **Aplicar**.

¿No sabe cuál teclado es cuál? Pulse una tecla y su tarjeta se ilumina.

![Ventana de multiseatcom con los dispositivos repartidos entre PC 1 y PC 2](../images/es_light.png)

## Dos cuentas de Steam en una PC

Steam se ejecuta una sola vez por PC, así que PC 2 necesita una copia.

1. Copie la carpeta de Steam a `C:\Steam-PC2`, sin `steamapps`, `userdata`, `config`, `logs` ni `dumps`.
2. Descargue [`tools/steam-pc2.ps1`](https://github.com/Hyunki6040/multiseat-com/blob/main/tools/steam-pc2.ps1) y ejecútelo en PowerShell como administrador:

```powershell
powershell -ExecutionPolicy Bypass -File steam-pc2.ps1 -User "cuenta de PC 2"
```

Desde entonces, el icono normal de Steam abre el Steam de cada persona. Cada una necesita su propia cuenta de Steam. Antes de quitar multiseatcom, ejecute el script una vez con `-Undo`.

## ¿Funcionan bien los juegos?

Aún no lo hemos medido. El procesador y la tarjeta gráfica se comparten, y la imagen de PC 2 pasa por el Escritorio remoto de Windows. Los juegos con anti-cheat no están probados y pueden negarse a abrir. Oficina, tareas e internet son lo seguro para PC 2.

## Una aplicación no se abre en PC 2

Probablemente sigue abierta en otra sesión de la misma cuenta. Pulse **Cerrar sesiones viejas** en la ventana de multiseatcom en PC 2.

[Volver al proyecto](https://github.com/Hyunki6040/multiseat-com/blob/main/README.es.md) · [Comparación con ASTER](aster-alternative.md)
