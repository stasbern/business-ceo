// Operator setup only. Nothing here contacts willhaben or grants access to it.
'use strict';
const {execFileSync}=require('node:child_process');
const fs=require('node:fs'),path=require('node:path');
const dir=path.resolve(__dirname,'../../data/tools/willhaben-mcp');
const repo='https://github.com/aliildan/willhaben-mcp.git',rev='3ddd9a39176a7e72ca255b7e8116b61b5fc6da73';
if(Number(process.versions.node.split('.')[0])<22)throw Error('Use Node 22+ with npm and git.');
if(!fs.existsSync(dir)){
  fs.mkdirSync(path.dirname(dir),{recursive:true});execFileSync('git',['clone','--no-checkout',repo,dir],{stdio:'inherit'});
  execFileSync('git',['checkout','--detach',rev],{cwd:dir,stdio:'inherit'});
}
const git=(...args)=>execFileSync('git',args,{cwd:dir,encoding:'utf8'}).trim();
if(git('rev-parse','HEAD')!==rev||git('status','--porcelain','--untracked-files=normal'))throw Error('Existing checkout is not the clean pinned revision. No changes made to it.');
for(const args of [['ci','--ignore-scripts','--no-fund','--no-audit'],['run','build']]){
  if(process.platform==='win32')execFileSync('cmd.exe',['/d','/c','npm.cmd',...args],{cwd:dir,stdio:'inherit'});
  else execFileSync('npm',args,{cwd:dir,stdio:'inherit'});
}
console.log('Installed pinned willhaben MCP locally. No listing was requested.');